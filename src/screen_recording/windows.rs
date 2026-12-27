#[path = "pointer_windows.rs"]
mod pointer;
use super::sink::{AudioFormat, AudioSampleFormat, NativeSink};
use super::{CaptureRect, CaptureTarget, RecordingOptions, RecordingTarget, RecordingTargets};
use std::{
    mem::size_of,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession, IDirect3D11CaptureFramePoolStatics2,
            IGraphicsCaptureSessionStatics,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, HWND, LPARAM, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
                ID3D11Texture2D,
            },
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::{IDXGIAdapter, IDXGIDevice},
            Gdi::{
                EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
            },
        },
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR,
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient,
            IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
            WAVEFORMATEXTENSIBLE, eConsole, eRender,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
            IsWindowVisible,
        },
    },
    core::{GUID, HRESULT, Interface, factory},
};

struct Apartment;
impl Apartment {
    fn new() -> Result<Self, String> {
        crate::screen_capture::ensure_capture_mta()?;
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|e| format!("Initialize native capture: {e}"))?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn capture_supported() -> Result<bool, String> {
    let statics = factory::<GraphicsCaptureSession, IGraphicsCaptureSessionStatics>()
        .map_err(|e| e.to_string())?;
    let mut supported = false;
    unsafe { (statics.vtable().IsSupported)(statics.as_raw(), &mut supported) }
        .ok()
        .map_err(|e| e.to_string())?;
    Ok(supported)
}
fn create_frame_pool(
    device: &IDirect3DDevice,
    size: SizeInt32,
) -> Result<Direct3D11CaptureFramePool, String> {
    let statics = factory::<Direct3D11CaptureFramePool, IDirect3D11CaptureFramePoolStatics2>()
        .map_err(|e| e.to_string())?;
    let mut pool = ptr::null_mut();
    unsafe {
        (statics.vtable().CreateFreeThreaded)(
            statics.as_raw(),
            device.as_raw(),
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
            &mut pool,
        )
    }
    .ok()
    .map_err(|e| format!("Create native frame pool: {e}"))?;
    if pool.is_null() {
        return Err("Native frame-pool factory returned no object".into());
    }
    Ok(unsafe { Direct3D11CaptureFramePool::from_raw(pool) })
}

fn rectangle(rect: RECT) -> Option<CaptureRect> {
    let width = rect.right.checked_sub(rect.left)?.try_into().ok()?;
    let height = rect.bottom.checked_sub(rect.top)?.try_into().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some(CaptureRect {
        x: rect.left,
        y: rect.top,
        width,
        height,
    })
}
fn window_bounds(id: u64) -> Result<CaptureRect, String> {
    let window = HWND(id as usize as *mut _);
    let mut bounds = RECT::default();
    let dwm = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut bounds as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
    };
    if dwm.is_err() || rectangle(bounds).is_none() {
        unsafe { GetWindowRect(window, &mut bounds) }
            .map_err(|error| format!("Read selected window geometry: {error}"))?;
    }
    rectangle(bounds).ok_or_else(|| "The selected window has no recording geometry".into())
}
pub(super) fn target_window_bounds(id: u64) -> Result<CaptureRect, String> {
    window_bounds(id)
}

fn intersection(a: CaptureRect, b: CaptureRect) -> Option<CaptureRect> {
    let x = i64::from(a.x).max(i64::from(b.x));
    let y = i64::from(a.y).max(i64::from(b.y));
    let right = (i64::from(a.x) + i64::from(a.width)).min(i64::from(b.x) + i64::from(b.width));
    let bottom = (i64::from(a.y) + i64::from(a.height)).min(i64::from(b.y) + i64::from(b.height));
    if right <= x || bottom <= y {
        return None;
    }
    Some(CaptureRect {
        x: x.try_into().ok()?,
        y: y.try_into().ok()?,
        width: (right - x).try_into().ok()?,
        height: (bottom - y).try_into().ok()?,
    })
}
unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    context: LPARAM,
) -> windows::core::BOOL {
    let targets = unsafe { &mut *(context.0 as *mut Vec<CaptureTarget>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool() {
        if let Some(bounds) = rectangle(info.monitorInfo.rcMonitor) {
            let length = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            targets.push(CaptureTarget {
                id: monitor.0 as usize as u64,
                label: String::from_utf16_lossy(&info.szDevice[..length]),
                bounds,
            });
        }
    }
    true.into()
}
unsafe extern "system" fn collect_window(window: HWND, context: LPARAM) -> windows::core::BOOL {
    if !unsafe { IsWindowVisible(window) }.as_bool() {
        return true.into();
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if pid == std::process::id() {
        return true.into();
    }
    let mut cloaked = 0u32;
    if unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
    {
        return true.into();
    }
    let mut title = [0u16; 1024];
    let length = unsafe { GetWindowTextW(window, &mut title) };
    if length <= 0 {
        return true.into();
    }
    let mut rect = RECT::default();
    if unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .is_err()
        && unsafe { GetWindowRect(window, &mut rect) }.is_err()
    {
        return true.into();
    }
    if let Some(bounds) = rectangle(rect) {
        unsafe { &mut *(context.0 as *mut Vec<CaptureTarget>) }.push(CaptureTarget {
            id: window.0 as usize as u64,
            label: String::from_utf16_lossy(&title[..length as usize]),
            bounds,
        });
    }
    true.into()
}
pub(super) fn available_targets() -> Result<RecordingTargets, String> {
    let mut displays = Vec::<CaptureTarget>::new();
    let mut windows = Vec::<CaptureTarget>::new();
    if !unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM((&mut displays as *mut Vec<CaptureTarget>) as isize),
        )
    }
    .as_bool()
    {
        return Err(format!(
            "Enumerate recording displays: {}",
            std::io::Error::last_os_error()
        ));
    }
    unsafe {
        EnumWindows(
            Some(collect_window),
            LPARAM((&mut windows as *mut Vec<CaptureTarget>) as isize),
        )
    }
    .map_err(|e| format!("Enumerate recording windows: {e}"))?;
    Ok(RecordingTargets { displays, windows })
}

fn application_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
    };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    Some(
        std::path::Path::new(&path)
            .file_stem()?
            .to_string_lossy()
            .into_owned(),
    )
}

pub(super) fn preflight_targets() -> Result<RecordingTargets, String> {
    let mut targets = available_targets()?;
    let mut names = std::collections::HashMap::new();
    for window in &mut targets.windows {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(HWND(window.id as usize as *mut _), Some(&mut pid)) };
        if let Some(app) = names.entry(pid).or_insert_with(|| application_name(pid))
            && !window.label.eq_ignore_ascii_case(app)
        {
            window.label = format!("{app} · {}", window.label);
        }
    }
    Ok(targets)
}

struct CaptureSource {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    closed: Arc<AtomicBool>,
    closed_token: i64,
    size: SizeInt32,
    bounds: Option<CaptureRect>,
    staging: Option<ID3D11Texture2D>,
    has_frame: bool,
}
impl Drop for CaptureSource {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
impl CaptureSource {
    fn new(
        item: GraphicsCaptureItem,
        bounds: Option<CaptureRect>,
        device: &IDirect3DDevice,
    ) -> Result<Self, String> {
        let size = item.Size().map_err(|e| e.to_string())?;
        if size.Width < 2 || size.Height < 2 || size.Width > 16384 || size.Height > 16384 {
            return Err("The recording target has no supported drawable size".into());
        }
        let pool = create_frame_pool(device, size)?;
        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| e.to_string())?;
        let closed = Arc::new(AtomicBool::new(false));
        let close_signal = closed.clone();
        let handler = TypedEventHandler::new(move |_, _| {
            close_signal.store(true, Ordering::Release);
            Ok(())
        });
        let closed_token = item.Closed(&handler).map_err(|e| e.to_string())?;
        let source = Self {
            item,
            pool,
            session,
            closed,
            closed_token,
            size,
            bounds,
            staging: None,
            has_frame: false,
        };
        source
            .session
            .SetIsCursorCaptureEnabled(false)
            .map_err(|e| {
                format!("Cannot capture a cursor-free base on this Windows version: {e}")
            })?;
        // Keep the system capture border. Disabling it needs a separate user access grant.
        source
            .session
            .StartCapture()
            .map_err(|e| format!("Start native screen capture: {e}"))?;
        Ok(source)
    }
    fn next_frame(
        &mut self,
        device: &IDirect3DDevice,
        d3d: &ID3D11Device,
        context: &ID3D11DeviceContext,
        timings: Option<&mut CaptureTimings>,
    ) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        if self.closed.load(Ordering::Acquire) {
            return Err(
                "The recorded window or display was closed; captured material is retained".into(),
            );
        }
        let mut latest = None;
        for _ in 0..2 {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(previous) = latest.take() {
                        let _: windows::core::Result<()> = Direct3D11CaptureFrame::Close(&previous);
                    }
                    latest = Some(frame);
                }
                Err(error)
                    if error.code() == HRESULT(0)
                        || error.code() == HRESULT(0x80004003u32 as i32) =>
                {
                    break;
                }
                Err(error) => return Err(format!("Read native capture frame: {error}")),
            }
        }
        let Some(frame) = latest else {
            return Ok(None);
        };
        let previous_size = self.size;
        let result = (|| {
            let size = frame.ContentSize().map_err(|e| e.to_string())?;
            if size.Width <= 0 || size.Height <= 0 {
                return Ok(None);
            }
            if size.Width > 16384 || size.Height > 16384 {
                return Err("Native capture dimensions exceed the recording limit".into());
            }
            if size != self.size {
                self.size = size;
                self.staging = None;
                return Ok(None);
            }
            let access: IDirect3DDxgiInterfaceAccess = frame
                .Surface()
                .map_err(|e| e.to_string())?
                .cast()
                .map_err(|e| e.to_string())?;
            let texture: ID3D11Texture2D =
                unsafe { access.GetInterface() }.map_err(|e| e.to_string())?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { texture.GetDesc(&mut desc) };
            if desc.Width < size.Width as u32 || desc.Height < size.Height as u32 {
                return Ok(None);
            }
            if self.staging.is_none() {
                desc.Usage = D3D11_USAGE_STAGING;
                desc.BindFlags = 0;
                desc.MiscFlags = 0;
                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                let mut staging = None;
                unsafe { d3d.CreateTexture2D(&desc, None, Some(&mut staging)) }
                    .map_err(|e| format!("Create CPU capture surface: {e}"))?;
                self.staging = staging;
            }
            let staging = self
                .staging
                .as_ref()
                .ok_or("Native capture surface unavailable")?;
            let readback_started = timings.as_ref().map(|_| Instant::now());
            unsafe { context.CopyResource(staging, &texture) };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe { context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
                .map_err(|e| format!("Map native capture frame: {e}"))?;
            let copy_started = readback_started.map(|_| Instant::now());
            let width = size.Width as u32;
            let height = size.Height as u32;
            let row_bytes = width as usize * 4;
            let result = if mapped.pData.is_null() || (mapped.RowPitch as usize) < row_bytes {
                Err("Native capture returned an invalid pixel stride".into())
            } else {
                let mut pixels = vec![0; row_bytes * height as usize];
                for row in 0..height as usize {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            (mapped.pData as *const u8).add(row * mapped.RowPitch as usize),
                            pixels.as_mut_ptr().add(row * row_bytes),
                            row_bytes,
                        )
                    };
                }
                self.has_frame = true;
                Ok(Some((width, height, pixels)))
            };
            unsafe { context.Unmap(staging, 0) };
            if let (Some(timings), Some(readback_started), Some(copy_started)) =
                (timings, readback_started, copy_started)
            {
                timings.readback += copy_started - readback_started;
                timings.cpu_copy += copy_started.elapsed();
                timings.read_frames += 1;
            }
            result
        })();
        let _ = frame.Close();
        if self.size != previous_size {
            self.pool
                .Recreate(
                    device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    self.size,
                )
                .map_err(|e| format!("Resize native frame pool: {e}"))?;
        }
        result
    }
}

#[derive(Default)]
struct CaptureTimings {
    readback: Duration,
    cpu_copy: Duration,
    read_frames: u64,
    polls: u64,
}

pub(super) fn capture(options: &RecordingOptions, sink: Arc<NativeSink>) -> Result<(), String> {
    let trace = std::env::var_os("AMEOW_RECORDING_TRACE").is_some();
    let setup_started = trace.then(Instant::now);
    let _apartment = Apartment::new()?;
    if !capture_supported()? {
        return Err("Windows Graphics Capture is unavailable on this system".into());
    }
    let mut d3d = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| format!("Create recording GPU device: {e}"))?;
    let d3d = d3d.ok_or("Recording GPU device unavailable")?;
    let context = context.ok_or("Recording GPU context unavailable")?;
    let dxgi: IDXGIDevice = d3d.cast().map_err(|e| e.to_string())?;
    let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .and_then(|d| d.cast())
        .map_err(|e| e.to_string())?;
    let interop: IGraphicsCaptureItemInterop =
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| format!("Windows capture requires Windows 10 1903 or later: {e}"))?;
    let mut sources = Vec::new();
    let region = match options.target {
        RecordingTarget::Region(rect) => {
            let monitors = available_targets()?.displays;
            for monitor in monitors
                .into_iter()
                .filter(|m| intersection(rect, m.bounds).is_some())
            {
                if sources.len() >= 16 {
                    return Err("Too many displays intersect the recording region".into());
                }
                let item = unsafe {
                    interop.CreateForMonitor::<GraphicsCaptureItem>(HMONITOR(
                        monitor.id as usize as *mut _,
                    ))
                }
                .map_err(|e| e.to_string())?;
                sources.push(CaptureSource::new(item, Some(monitor.bounds), &device)?);
            }
            if sources.is_empty() {
                return Err("The selected region does not intersect an available display".into());
            }
            Some(rect)
        }
        RecordingTarget::Display(id) => {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = HMONITOR(id as usize as *mut _);
            if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                return Err("The selected display is no longer available".into());
            }
            let item = unsafe { interop.CreateForMonitor::<GraphicsCaptureItem>(monitor) }
                .map_err(|e| e.to_string())?;
            sources.push(CaptureSource::new(
                item,
                rectangle(info.rcMonitor),
                &device,
            )?);
            None
        }
        RecordingTarget::Window(id) => {
            let window = HWND(id as usize as *mut _);
            if !unsafe { IsWindow(Some(window)) }.as_bool() {
                return Err("The selected recording window no longer exists".into());
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
            if pid == std::process::id() {
                return Err("Choose a window outside Ameow to record".into());
            }
            let item = unsafe { interop.CreateForWindow::<GraphicsCaptureItem>(window) }
                .map_err(|e| format!("The selected window cannot be captured: {e}"))?;
            sources.push(CaptureSource::new(item, None, &device)?);
            None
        }
    };
    let _pointer = if sink.controls.cursor || sink.controls.clicks {
        let bounds = match options.target {
            RecordingTarget::Region(rect) => rect,
            RecordingTarget::Window(id) => window_bounds(id)?,
            RecordingTarget::Display(_) => sources
                .first()
                .and_then(|source| source.bounds)
                .ok_or("Pointer display geometry unavailable")?,
        };
        Some(pointer::PointerOwner::start(
            sink.clone(),
            options.target.clone(),
            bounds,
        )?)
    } else {
        None
    };
    let _audio = options
        .system_audio
        .then(|| AudioOwner::start(sink.clone()))
        .transpose()?;
    let mut canvas = region.map(|r| {
        let mut p = vec![0; r.width as usize * r.height as usize * 4];
        for a in p[3..].iter_mut().step_by(4) {
            *a = 255;
        }
        p
    });
    let started = Instant::now();
    if let Some(setup_started) = setup_started {
        eprintln!(
            "recording_trace phase=wgc_setup phase_ms={}",
            setup_started.elapsed().as_millis()
        );
    }
    let mut timings = trace.then(CaptureTimings::default);
    let interval = Duration::from_secs_f64(1.0 / f64::from(options.fps));
    let mut next_poll = started;
    while !sink.is_stopping() {
        if let RecordingTarget::Window(id) = options.target {
            if !unsafe { IsWindow(Some(HWND(id as usize as *mut _))) }.as_bool() {
                return Err("The recorded window was closed; captured material is retained".into());
            }
        }
        let mut changed = false;
        for source in &mut sources {
            if let Some((width, height, pixels)) =
                source.next_frame(&device, &d3d, &context, timings.as_mut())?
            {
                if let (Some(region), Some(canvas), Some(bounds)) =
                    (region, canvas.as_mut(), source.bounds)
                {
                    let visible = CaptureRect {
                        width: width.min(bounds.width),
                        height: height.min(bounds.height),
                        ..bounds
                    };
                    if let Some(part) = intersection(region, visible) {
                        for row in 0..part.height as usize {
                            let source_offset = (((part.y as i64 - bounds.y as i64) as usize
                                + row)
                                * width as usize
                                + (part.x as i64 - bounds.x as i64) as usize)
                                * 4;
                            let destination_offset = (((part.y as i64 - region.y as i64) as usize
                                + row)
                                * region.width as usize
                                + (part.x as i64 - region.x as i64) as usize)
                                * 4;
                            let count = part.width as usize * 4;
                            canvas[destination_offset..destination_offset + count]
                                .copy_from_slice(&pixels[source_offset..source_offset + count]);
                        }
                    }
                    changed = true;
                } else {
                    sink.submit_video(width, height, pixels)?;
                }
            }
        }
        if changed && sources.iter().all(|s| s.has_frame) {
            if let (Some(region), Some(canvas)) = (region, &canvas) {
                sink.submit_video(region.width, region.height, canvas.clone())?;
            }
        }
        if started.elapsed() > Duration::from_secs(10) && sources.iter().any(|s| !s.has_frame) {
            return Err("The selected target did not provide a drawable frame; it may be minimized or protected".into());
        }
        if let Some(timings) = &mut timings {
            timings.polls += 1;
        }
        next_poll += interval;
        let now = Instant::now();
        if now.saturating_duration_since(next_poll) >= interval {
            // Resume at the current cadence after a stall instead of polling in a burst.
            next_poll = now + Duration::from_millis(1);
        }
        let delay = next_poll.saturating_duration_since(now);
        if !delay.is_zero() {
            thread::sleep(delay);
        }
    }
    if let Some(timings) = timings {
        eprintln!(
            "recording_trace phase=wgc_summary polls={} read_frames={} readback_ms={} cpu_copy_ms={}",
            timings.polls,
            timings.read_frames,
            timings.readback.as_millis(),
            timings.cpu_copy.as_millis()
        );
    }
    Ok(())
}

struct AudioOwner {
    stop: Arc<AtomicBool>,
    owner: Option<thread::JoinHandle<()>>,
}
impl AudioOwner {
    fn start(sink: Arc<NativeSink>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let owner = thread::Builder::new()
            .name("recording-system-audio".into())
            .spawn(move || {
                if let Err(error) = loopback(&sink, &signal) {
                    sink.audio_unavailable(error);
                }
            })
            .map_err(|e| format!("Start system-audio owner: {e}"))?;
        Ok(Self {
            stop,
            owner: Some(owner),
        })
    }
}
impl Drop for AudioOwner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}
struct MixFormat(*mut WAVEFORMATEX);
impl Drop for MixFormat {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}
struct AudioRunning(IAudioClient);
impl Drop for AudioRunning {
    fn drop(&mut self) {
        let _ = unsafe { self.0.Stop() };
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(counter: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}
fn qpc_frequency() -> Option<u64> {
    let mut frequency = 0;
    (unsafe { QueryPerformanceFrequency(&mut frequency) } != 0 && frequency > 0)
        .then_some(frequency as u64)
}
fn frame_time(frames: u64, sample_rate: u32) -> Duration {
    let rate = u64::from(sample_rate);
    Duration::new(
        frames / rate,
        ((frames % rate) * 1_000_000_000 / rate) as u32,
    )
}
fn qpc_now(frequency: u64) -> Option<Duration> {
    let mut counter = 0;
    if unsafe { QueryPerformanceCounter(&mut counter) } == 0 || counter < 0 {
        return None;
    }
    let counter = counter as u64;
    Some(Duration::new(
        counter / frequency,
        ((u128::from(counter % frequency) * 1_000_000_000) / u128::from(frequency)) as u32,
    ))
}
struct AudioClockAnchor {
    position: u64,
    at: Duration,
}
impl AudioClockAnchor {
    fn at_position(&self, position: u64, sample_rate: u32) -> Duration {
        if position >= self.position {
            self.at
                .saturating_add(frame_time(position - self.position, sample_rate))
        } else {
            self.at
                .saturating_sub(frame_time(self.position - position, sample_rate))
        }
    }
}
fn loopback(sink: &NativeSink, stop: &AtomicBool) -> Result<(), String> {
    let _apartment = Apartment::new()?;
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("System-audio endpoint enumeration: {e}"))?;
    let endpoint = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|e| format!("No default system playback device: {e}"))?;
    let client: IAudioClient = unsafe { endpoint.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Open system playback loopback: {e}"))?;
    let mix = MixFormat(unsafe { client.GetMixFormat() }.map_err(|e| e.to_string())?);
    if mix.0.is_null() {
        return Err("The playback device did not provide its native audio format".into());
    }
    let wave = unsafe { ptr::read_unaligned(mix.0) };
    let subtype = if wave.wFormatTag == 0xfffe && wave.cbSize >= 22 {
        unsafe { ptr::read_unaligned(mix.0.cast::<WAVEFORMATEXTENSIBLE>()) }.SubFormat
    } else if matches!(wave.wFormatTag, 1 | 3) {
        GUID::from_u128(if wave.wFormatTag == 3 {
            0x00000003_0000_0010_8000_00aa00389b71
        } else {
            0x00000001_0000_0010_8000_00aa00389b71
        })
    } else {
        return Err("The system playback format is not uncompressed PCM audio".into());
    };
    let sample_format = match (subtype, wave.wBitsPerSample) {
        (guid, 32) if guid == GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71) => {
            AudioSampleFormat::F32
        }
        (guid, 16) if guid == GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71) => {
            AudioSampleFormat::I16
        }
        (guid, 32) if guid == GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71) => {
            AudioSampleFormat::I32
        }
        (guid, 8) if guid == GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71) => {
            AudioSampleFormat::U8
        }
        _ => return Err("The system playback format is not supported for loopback capture".into()),
    };
    let bytes_per_sample = match sample_format {
        AudioSampleFormat::F32 | AudioSampleFormat::I32 => 4,
        AudioSampleFormat::I16 => 2,
        AudioSampleFormat::U8 => 1,
    };
    let block = usize::from(wave.nChannels) * bytes_per_sample;
    if block == 0 || usize::from(wave.nBlockAlign) != block {
        return Err("The system playback format has an invalid sample alignment".into());
    }
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            1_000_000,
            0,
            mix.0,
            None,
        )
    }
    .map_err(|e| format!("Initialize WASAPI system loopback: {e}"))?;
    let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(|e| e.to_string())?;
    let format = AudioFormat {
        sample_rate: wave.nSamplesPerSec,
        channels: wave.nChannels,
        sample_format,
    };
    sink.configure_audio(format)
        .inspect_err(|e| sink.fail(e.clone()))?;
    unsafe { client.Start() }.map_err(|e| format!("Start WASAPI system loopback: {e}"))?;
    let _running = AudioRunning(client);
    let frequency = qpc_frequency();
    let mut clock: Option<AudioClockAnchor> = None;
    while !stop.load(Ordering::Acquire) && !sink.is_stopping() {
        while unsafe { capture.GetNextPacketSize() }
            .map_err(|e| format!("Read system playback packets: {e}"))?
            > 0
        {
            let mut data = ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;
            let mut position = 0;
            let mut packet_qpc = 0;
            unsafe {
                capture.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    Some(&mut position),
                    Some(&mut packet_qpc),
                )
            }
            .map_err(|e| format!("Read system playback samples: {e}"))?;
            if frames == 0 {
                continue;
            }
            let received_at = sink.elapsed();
            let host_now = frequency.and_then(qpc_now);
            let result: Result<(Duration, Vec<u8>), String> = (|| {
                let bytes = (frames as usize)
                    .checked_mul(block)
                    .ok_or("System audio packet length overflow")?;
                if bytes > 16 * 1024 * 1024 {
                    return Err("System audio packet exceeds the bounded buffer limit".into());
                }
                let timestamp_valid = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0;
                let first_sample_at = if timestamp_valid {
                    if clock.is_none() {
                        if let Some(now) = host_now {
                            let packet_host = Duration::new(
                                packet_qpc / 10_000_000,
                                ((packet_qpc % 10_000_000) * 100) as u32,
                            );
                            clock = Some(AudioClockAnchor {
                                position,
                                at: sink.timestamp_from_host(packet_host, now),
                            });
                        }
                    }
                    clock
                        .as_ref()
                        .map(|anchor| anchor.at_position(position, wave.nSamplesPerSec))
                } else {
                    None
                }
                .unwrap_or_else(|| {
                    received_at.saturating_sub(frame_time(u64::from(frames), wave.nSamplesPerSec))
                });
                let packet = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    vec![
                        if sample_format == AudioSampleFormat::U8 {
                            128
                        } else {
                            0
                        };
                        bytes
                    ]
                } else {
                    if data.is_null() && bytes > 0 {
                        return Err("System playback returned an empty sample pointer".into());
                    }
                    unsafe { std::slice::from_raw_parts(data, bytes) }.to_vec()
                };
                Ok((first_sample_at, packet))
            })();
            let released = unsafe { capture.ReleaseBuffer(frames) }.map_err(|e| e.to_string());
            released?;
            let (first_sample_at, packet) = result?;
            sink.submit_audio(first_sample_at, &packet)
                .inspect_err(|e| sink.fail(e.clone()))?;
            if stop.load(Ordering::Acquire) || sink.is_stopping() {
                break;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn device_audio_timestamps_preserve_start_gap_and_overlapping_positions() {
    let anchor = AudioClockAnchor {
        position: 100,
        at: Duration::from_millis(50),
    };
    assert_eq!(anchor.at_position(100, 1000), Duration::from_millis(50));
    assert_eq!(anchor.at_position(110, 1000), Duration::from_millis(60));
    assert_eq!(anchor.at_position(140, 1000), Duration::from_millis(90));
    assert_eq!(anchor.at_position(90, 1000), Duration::from_millis(40));
}
