#[path = "pointer_macos.rs"]
mod pointer;
use super::sink::{AudioFormat, AudioSampleFormat, NativeSink};
use super::{CaptureRect, CaptureTarget, RecordingOptions, RecordingTarget, RecordingTargets};
use block2::RcBlock;
use objc2::{
    AnyThread, DefinedClass, Encode, Encoding, RefEncode, class, define_class, extern_protocol,
    msg_send,
    rc::{Allocated, Retained, autoreleasepool},
    runtime::Bool,
    sel,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use std::{
    ffi::{c_char, c_void},
    mem, ptr, slice,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

type Object = NSObject;
#[repr(C)]
struct OpaqueSampleBuffer {
    _private: [u8; 0],
}
unsafe impl RefEncode for OpaqueSampleBuffer {
    const ENCODING_REF: Encoding =
        Encoding::Pointer(&Encoding::Struct("opaqueCMSampleBuffer", &[]));
}
type SampleBuffer = *mut OpaqueSampleBuffer;
#[repr(C)]
struct OpaqueClock {
    _private: [u8; 0],
}
unsafe impl RefEncode for OpaqueClock {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("OpaqueCMClock", &[]));
}
type Queue = *mut c_void;
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}
unsafe impl Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING],
    );
}
unsafe impl RefEncode for CMTime {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}
#[repr(C)]
#[derive(Clone, Copy)]
struct AudioDescription {
    sample_rate: f64,
    format_id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits_per_channel: u32,
    reserved: u32,
}
#[repr(C)]
struct AudioBuffer {
    channels: u32,
    bytes: u32,
    data: *const u8,
}

#[link(name = "ScreenCaptureKit", kind = "framework")]
unsafe extern "C" {
    static SCStreamFrameInfoStatus: *const c_void;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGDisplayIsActive(display: u32) -> u32;
    fn CGEventCreate(source: *const c_void) -> *const c_void;
    fn CGEventGetLocation(event: *const c_void) -> NSPoint;
    fn CGWindowListCopyWindowInfo(options: u32, relative_window: u32) -> *const c_void;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> u8;
}
#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferIsValid(sample: SampleBuffer) -> bool;
    fn CMSampleBufferGetImageBuffer(sample: SampleBuffer) -> *mut c_void;
    fn CMSampleBufferGetFormatDescription(sample: SampleBuffer) -> *const c_void;
    fn CMSampleBufferGetNumSamples(sample: SampleBuffer) -> isize;
    fn CMSampleBufferGetPresentationTimeStamp(sample: SampleBuffer) -> CMTime;
    fn CMClockGetHostTimeClock() -> *const c_void;
    fn CMClockGetTime(clock: *const c_void) -> CMTime;
    fn CMSyncConvertTime(time: CMTime, from: *const c_void, to: *const c_void) -> CMTime;
    fn CMSampleBufferGetSampleAttachmentsArray(sample: SampleBuffer, create: bool)
    -> *const c_void;
    fn CMAudioFormatDescriptionGetStreamBasicDescription(
        description: *const c_void,
    ) -> *const AudioDescription;
    fn CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sample: SampleBuffer,
        needed: *mut usize,
        list: *mut c_void,
        list_size: usize,
        structure_allocator: *const c_void,
        block_allocator: *const c_void,
        flags: u32,
        retained_block: *mut *const c_void,
    ) -> i32;
}
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: *mut c_void) -> *const u8;
    fn CVPixelBufferGetWidth(buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetBytesPerRow(buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetPixelFormatType(buffer: *mut c_void) -> u32;
}
#[link(name = "System")]
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Queue;
    fn dispatch_sync_f(
        queue: Queue,
        context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void),
    );
    fn dispatch_release(object: *mut c_void);
}

extern_protocol!(
    unsafe trait SCStreamOutput: NSObjectProtocol {}
);
extern_protocol!(
    unsafe trait SCStreamDelegate: NSObjectProtocol {}
);

struct CallbackState {
    sink: Arc<NativeSink>,
    expected_stop: AtomicBool,
    sample_failed: AtomicBool,
    audio_only: bool,
}
define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = AnyThread]
    #[ivars = CallbackState]
    struct StreamReceiver;

    unsafe impl NSObjectProtocol for StreamReceiver {}
    unsafe impl SCStreamOutput for StreamReceiver {}
    unsafe impl SCStreamDelegate for StreamReceiver {}

    impl StreamReceiver {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output_sample(&self, stream: &Object, sample: SampleBuffer, kind: isize) {
            let state = self.ivars();
            if state.expected_stop.load(Ordering::Acquire) || state.sample_failed.load(Ordering::Acquire) || state.sink.is_stopping() { return; }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                autoreleasepool(|_| match kind {
                    0 => video_sample(sample, &state.sink),
                    1 => audio_sample(stream, sample, &state.sink),
                    _ => Ok(()),
                })
            })).unwrap_or_else(|_| Err("ScreenCaptureKit sample callback panicked".into()));
            if let Err(error) = result {
                state.sample_failed.store(true, Ordering::Release);
                if kind == 1 { state.sink.audio_unavailable(error); }
                else { state.sink.fail(error); }
            }
        }

        #[unsafe(method(stream:didStopWithError:))]
        fn stream_stopped(&self, _stream: &Object, error: &Object) {
            let state = self.ivars();
            if state.expected_stop.load(Ordering::Acquire) { return; }
            state.sample_failed.store(true, Ordering::Release);
            let message = format!("ScreenCaptureKit stopped: {}", error_text(error));
            if state.audio_only { state.sink.audio_unavailable(message); }
            else { state.sink.fail(message); }
        }
    }
);
impl StreamReceiver {
    fn new(sink: Arc<NativeSink>, audio_only: bool) -> Retained<Self> {
        let object = Self::alloc().set_ivars(CallbackState {
            sink,
            expected_stop: AtomicBool::new(false),
            sample_failed: AtomicBool::new(false),
            audio_only,
        });
        unsafe { msg_send![super(object), init] }
    }
}

fn error_text(error: &Object) -> String {
    let description: Option<Retained<NSString>> = unsafe { msg_send![error, localizedDescription] };
    description.map_or_else(|| "unknown native error".into(), |text| text.to_string())
}
fn native_error(error: *mut Object, fallback: &str) -> String {
    unsafe { error.as_ref() }.map_or_else(|| fallback.into(), error_text)
}

// SCShareableContent and its immutable descriptors are transferred once to the recording owner.
struct ContentResult(Result<Retained<Object>, String>);
unsafe impl Send for ContentResult {}

fn require_permission() -> Result<(), String> {
    if unsafe { CGPreflightScreenCaptureAccess() } {
        return Ok(());
    }
    let granted = unsafe { CGRequestScreenCaptureAccess() };
    if granted && unsafe { CGPreflightScreenCaptureAccess() } {
        return Ok(());
    }
    Err("Screen Recording permission is required. Allow Ameow in System Settings > Privacy & Security > Screen Recording, then reopen Ameow if macOS requests it.".into())
}
fn shareable_content_request() -> mpsc::Receiver<ContentResult> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let completion = RcBlock::new(move |content: *mut Object, error: *mut Object| {
        let result = if !error.is_null() {
            Err(native_error(error, "Cannot enumerate screen content"))
        } else {
            unsafe { Retained::retain(content) }
                .ok_or_else(|| "ScreenCaptureKit returned no screen content".into())
        };
        let _ = sender.send(ContentResult(result));
    });
    unsafe {
        let _: () = msg_send![class!(SCShareableContent),
            getShareableContentExcludingDesktopWindows: Bool::YES
            onScreenWindowsOnly: Bool::NO
            completionHandler: &*completion];
    }
    receiver
}
fn shareable_content() -> Result<Retained<Object>, String> {
    require_permission()?;
    shareable_content_request()
        .recv_timeout(Duration::from_secs(30))
        .map_err(|_| {
            "Timed out enumerating ScreenCaptureKit content; permission may require reopening Ameow"
                .to_string()
        })?
        .0
}
fn objects(object: &Object, selector: &str) -> Vec<Retained<Object>> {
    let array: Retained<NSArray<Object>> = unsafe {
        match selector {
            "displays" => msg_send![object, displays],
            "windows" => msg_send![object, windows],
            "applications" => msg_send![object, applications],
            _ => unreachable!(),
        }
    };
    (0..array.count())
        .map(|index| array.objectAtIndex(index))
        .collect()
}
fn own_application(object: &Object) -> bool {
    let process: i32 = unsafe { msg_send![object, processID] };
    process == std::process::id() as i32
}
fn window_is_own(window: &Object) -> bool {
    let owner: Option<Retained<Object>> = unsafe { msg_send![window, owningApplication] };
    owner.as_ref().is_some_and(|owner| own_application(owner))
}

#[derive(Clone, Copy)]
struct DisplayGeometry {
    id: u32,
    points: NSRect,
    pixels: CaptureRect,
    scale_x: f64,
    scale_y: f64,
}
impl DisplayGeometry {
    fn get(display: &Object) -> Result<Self, String> {
        let id: u32 = unsafe { msg_send![display, displayID] };
        let mapping = crate::screen_capture::displays()?
            .into_iter()
            .find(|mapping| mapping.id == u64::from(id))
            .ok_or("The selected display has no desktop coordinate mapping")?;
        Self::from_mapping(&mapping)
    }
    fn from_mapping(mapping: &crate::screen_capture::DisplayMapping) -> Result<Self, String> {
        let physical = mapping.physical;
        if physical.width == 0
            || physical.height == 0
            || physical.width > 16384
            || physical.height > 16384
        {
            return Err("Display exceeds supported capture dimensions".into());
        }
        Ok(Self {
            id: u32::try_from(mapping.id)
                .map_err(|_| "Native display ID is outside CoreGraphics range")?,
            points: NSRect::new(
                NSPoint::new(mapping.logical.x, mapping.logical.y),
                NSSize::new(mapping.logical.width, mapping.logical.height),
            ),
            pixels: CaptureRect {
                x: physical.x,
                y: physical.y,
                width: physical.width,
                height: physical.height,
            },
            scale_x: mapping.scale_x,
            scale_y: mapping.scale_y,
        })
    }
    fn contains(&self, rect: CaptureRect) -> bool {
        i64::from(rect.x) >= i64::from(self.pixels.x)
            && i64::from(rect.y) >= i64::from(self.pixels.y)
            && i64::from(rect.x) + i64::from(rect.width)
                <= i64::from(self.pixels.x) + i64::from(self.pixels.width)
            && i64::from(rect.y) + i64::from(rect.height)
                <= i64::from(self.pixels.y) + i64::from(self.pixels.height)
    }
    fn source_rect(&self, region: CaptureRect) -> NSRect {
        NSRect::new(
            NSPoint::new(
                f64::from(region.x - self.pixels.x) / self.scale_x,
                f64::from(region.y - self.pixels.y) / self.scale_y,
            ),
            NSSize::new(
                f64::from(region.width) / self.scale_x,
                f64::from(region.height) / self.scale_y,
            ),
        )
    }
}

pub(super) fn target_window_bounds(id: u64) -> Result<CaptureRect, String> {
    let rect = crate::screen_capture::window_logical_bounds(id)?;
    let mappings = crate::screen_capture::displays()?;
    let overlap = |m: &&crate::screen_capture::DisplayMapping| {
        let w = (rect.x + rect.width).min(m.logical.x + m.logical.width) - rect.x.max(m.logical.x);
        let h =
            (rect.y + rect.height).min(m.logical.y + m.logical.height) - rect.y.max(m.logical.y);
        w.max(0.) * h.max(0.)
    };
    let display = mappings
        .iter()
        .filter(|m| overlap(m) > 0.)
        .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
        .ok_or("The selected window is outside all active displays")?;
    Ok(CaptureRect {
        x: (f64::from(display.physical.x) + (rect.x - display.logical.x) * display.scale_x).floor()
            as i32,
        y: (f64::from(display.physical.y) + (rect.y - display.logical.y) * display.scale_y).floor()
            as i32,
        width: (rect.width * display.scale_x).round() as u32,
        height: (rect.height * display.scale_y).round() as u32,
    })
}

pub(super) fn available_targets() -> Result<RecordingTargets, String> {
    targets(false)
}
pub(super) fn preflight_targets() -> Result<RecordingTargets, String> {
    targets(true)
}
fn targets(include_application: bool) -> Result<RecordingTargets, String> {
    autoreleasepool(|_| {
        let content = shareable_content()?;
        let mut targets = RecordingTargets {
            displays: Vec::new(),
            windows: Vec::new(),
        };
        let mut geometries = Vec::new();
        for display in objects(&content, "displays") {
            let geometry = DisplayGeometry::get(&display)?;
            targets.displays.push(CaptureTarget {
                id: u64::from(geometry.id),
                label: format!(
                    "Display {} ({} × {})",
                    geometry.id, geometry.pixels.width, geometry.pixels.height
                ),
                bounds: geometry.pixels,
            });
            geometries.push(geometry);
        }
        for window in objects(&content, "windows") {
            if window_is_own(&window) {
                continue;
            }
            let id: u32 = unsafe { msg_send![&*window, windowID] };
            let frame: NSRect = unsafe { msg_send![&*window, frame] };
            if frame.size.width < 2.0 || frame.size.height < 2.0 {
                continue;
            }
            let geometry = geometries
                .iter()
                .find(|display| {
                    frame.origin.x >= display.points.origin.x
                        && frame.origin.x < display.points.origin.x + display.points.size.width
                        && frame.origin.y >= display.points.origin.y
                        && frame.origin.y < display.points.origin.y + display.points.size.height
                })
                .or_else(|| geometries.first());
            let Some(display) = geometry else {
                continue;
            };
            let title: Option<Retained<NSString>> = unsafe { msg_send![&*window, title] };
            let label = title
                .map(|value| value.to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| format!("Window {id}"));
            let label = if include_application {
                let owner: Option<Retained<Object>> =
                    unsafe { msg_send![&*window, owningApplication] };
                let app: Option<Retained<NSString>> =
                    owner.and_then(|owner| unsafe { msg_send![&*owner, applicationName] });
                match app.map(|name| name.to_string()) {
                    Some(name) if !name.is_empty() && name != label => format!("{name} · {label}"),
                    _ => label,
                }
            } else {
                label
            };
            targets.windows.push(CaptureTarget {
                id: u64::from(id),
                label,
                bounds: CaptureRect {
                    x: (f64::from(display.pixels.x)
                        + (frame.origin.x - display.points.origin.x) * display.scale_x)
                        .floor() as i32,
                    y: (f64::from(display.pixels.y)
                        + (frame.origin.y - display.points.origin.y) * display.scale_y)
                        .floor() as i32,
                    width: (frame.size.width * display.scale_x).round() as u32,
                    height: (frame.size.height * display.scale_y).round() as u32,
                },
            });
        }
        Ok(targets)
    })
}

fn display_filter(
    display: &Object,
    content: &Object,
) -> Result<(Retained<Object>, Vec<u64>), String> {
    let excluded: Vec<_> = objects(content, "applications")
        .into_iter()
        .filter(|application| own_application(application))
        .collect();
    let excluded = NSArray::from_retained_slice(&excluded);
    let notes = crate::screen_capture::visible_notes_window_ids()?;
    let included: Vec<_> = objects(content, "windows")
        .into_iter()
        .filter(|window| {
            let id: u32 = unsafe { msg_send![&**window, windowID] };
            notes.contains(&u64::from(id))
        })
        .collect();
    let mut included_ids: Vec<u64> = included
        .iter()
        .map(|window| {
            let id: u32 = unsafe { msg_send![&**window, windowID] };
            u64::from(id)
        })
        .collect();
    included_ids.sort_unstable();
    let included = NSArray::from_retained_slice(&included);
    let allocated: Allocated<Object> = unsafe { msg_send![class!(SCContentFilter), alloc] };
    let filter: Option<Retained<Object>> = unsafe {
        msg_send![allocated,
        initWithDisplay: display excludingApplications: &*excluded exceptingWindows: &*included]
    };
    filter
        .map(|filter| (filter, included_ids))
        .ok_or_else(|| "Cannot create ScreenCaptureKit display filter".into())
}
fn video_configuration(
    width: u32,
    height: u32,
    fps: u32,
    source: Option<NSRect>,
) -> Result<Retained<Object>, String> {
    let configuration: Retained<Object> = unsafe { msg_send![class!(SCStreamConfiguration), new] };
    if !configuration.respondsToSelector(sel!(setCapturesAudio:)) {
        return Err("Native recording with system audio requires macOS 13 or later".into());
    }
    unsafe {
        let _: () = msg_send![&*configuration, setWidth: width as usize];
        let _: () = msg_send![&*configuration, setHeight: height as usize];
        let _: () = msg_send![&*configuration, setPixelFormat: BGRA];
        let _: () = msg_send![&*configuration, setMinimumFrameInterval: CMTime { value: 1, timescale: fps as i32, flags: 1, epoch: 0 }];
        let _: () = msg_send![&*configuration, setQueueDepth: 3isize];
        let _: () = msg_send![&*configuration, setShowsCursor: Bool::NO];
        let _: () = msg_send![&*configuration, setCapturesAudio: Bool::NO];
        if let Some(source) = source {
            let _: () = msg_send![&*configuration, setSourceRect: source];
        }
    }
    Ok(configuration)
}

struct DispatchQueue(Queue);
impl DispatchQueue {
    fn new(audio: bool) -> Result<Self, String> {
        let label = if audio {
            c"Ameow.system-audio"
        } else {
            c"Ameow.screen-video"
        };
        let queue = unsafe { dispatch_queue_create(label.as_ptr(), ptr::null()) };
        if queue.is_null() {
            return Err("Cannot create ScreenCaptureKit sample queue".into());
        }
        Ok(Self(queue))
    }
    fn drain(&self) {
        unsafe extern "C" fn barrier(_: *mut c_void) {}
        unsafe { dispatch_sync_f(self.0, ptr::null_mut(), barrier) };
    }
}
impl Drop for DispatchQueue {
    fn drop(&mut self) {
        unsafe { dispatch_release(self.0) };
    }
}

struct StreamOwner {
    stream: Retained<Object>,
    receiver: Retained<StreamReceiver>,
    queue: DispatchQueue,
    kind: isize,
    stopped: bool,
}
impl StreamOwner {
    fn new(
        filter: &Object,
        configuration: &Object,
        sink: Arc<NativeSink>,
        audio: bool,
    ) -> Result<Self, String> {
        let receiver = StreamReceiver::new(sink, audio);
        let allocated: Allocated<Object> = unsafe { msg_send![class!(SCStream), alloc] };
        let stream: Option<Retained<Object>> = unsafe {
            msg_send![allocated,
            initWithFilter: filter configuration: configuration delegate: &*receiver]
        };
        let stream = stream.ok_or("Cannot initialize ScreenCaptureKit stream")?;
        let queue = DispatchQueue::new(audio)?;
        let mut error: *mut Object = ptr::null_mut();
        let kind = if audio { 1isize } else { 0isize };
        let added: Bool = unsafe {
            msg_send![&*stream, addStreamOutput: &*receiver type: kind
            sampleHandlerQueue: queue.0.cast::<Object>() error: &mut error]
        };
        if !added.as_bool() {
            return Err(native_error(
                error,
                "Cannot add ScreenCaptureKit stream output",
            ));
        }
        let mut owner = Self {
            stream,
            receiver,
            queue,
            kind,
            stopped: false,
        };
        owner.start()?;
        Ok(owner)
    }
    fn start(&mut self) -> Result<(), String> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let completion = RcBlock::new(move |error: *mut Object| {
            let result = if error.is_null() {
                Ok(())
            } else {
                Err(native_error(error, "Cannot start screen recording"))
            };
            let _ = sender.send(result);
        });
        unsafe {
            let _: () = msg_send![&*self.stream, startCaptureWithCompletionHandler: &*completion];
        }
        receiver
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "ScreenCaptureKit start timed out".to_string())?
    }
    fn update_filter(&self, filter: &Object) -> mpsc::Receiver<Result<(), String>> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let completion = RcBlock::new(move |error: *mut Object| {
            let result = if error.is_null() {
                Ok(())
            } else {
                Err(native_error(
                    error,
                    "Cannot refresh visible Notes capture policy",
                ))
            };
            let _ = sender.send(result);
        });
        unsafe {
            let _: () = msg_send![&*self.stream, updateContentFilter: filter completionHandler: &*completion];
        }
        receiver
    }
    fn stop(&mut self) -> Result<(), String> {
        if self.stopped {
            return Ok(());
        }
        self.stopped = true;
        self.receiver
            .ivars()
            .expected_stop
            .store(true, Ordering::Release);
        let (sender, receiver) = mpsc::sync_channel(1);
        let completion = RcBlock::new(move |error: *mut Object| {
            let result = if error.is_null() {
                Ok(())
            } else {
                Err(native_error(error, "Cannot stop screen recording"))
            };
            let _ = sender.send(result);
        });
        unsafe {
            let _: () = msg_send![&*self.stream, stopCaptureWithCompletionHandler: &*completion];
        }
        let result = receiver
            .recv_timeout(Duration::from_secs(15))
            .map_err(|_| "ScreenCaptureKit stop timed out".to_string())
            .and_then(|result| result);
        let mut error: *mut Object = ptr::null_mut();
        let removed: Bool = unsafe {
            msg_send![&*self.stream, removeStreamOutput: &*self.receiver type: self.kind error: &mut error]
        };
        self.queue.drain();
        if !removed.as_bool() && result.is_ok() {
            return Err(native_error(error, "Cannot remove ScreenCaptureKit output"));
        }
        result
    }
}
impl Drop for StreamOwner {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub(super) fn capture(options: &RecordingOptions, sink: Arc<NativeSink>) -> Result<(), String> {
    autoreleasepool(|_| {
        let content = shareable_content()?;
        if sink.is_stopping() {
            return Ok(());
        }
        let displays = objects(&content, "displays");
        let selected_display;
        let mut pointer_display = None;
        let mut applied_notes = Vec::new();
        let (filter, width, height, source_rect) = match options.target.clone() {
            RecordingTarget::Window(id) => {
                let window = objects(&content, "windows")
                    .into_iter()
                    .find(|window| {
                        let native_id: u32 = unsafe { msg_send![&**window, windowID] };
                        u64::from(native_id) == id
                    })
                    .ok_or("The selected window is no longer available")?;
                if window_is_own(&window) {
                    return Err("Ameow control windows are excluded from recording".into());
                }
                let frame: NSRect = unsafe { msg_send![&*window, frame] };
                let display = displays
                    .iter()
                    .find(|display| {
                        DisplayGeometry::get(display).is_ok_and(|geometry| {
                            frame.origin.x >= geometry.points.origin.x
                                && frame.origin.x
                                    < geometry.points.origin.x + geometry.points.size.width
                                && frame.origin.y >= geometry.points.origin.y
                                && frame.origin.y
                                    < geometry.points.origin.y + geometry.points.size.height
                        })
                    })
                    .or_else(|| displays.first())
                    .ok_or("No active display is available")?;
                let geometry = DisplayGeometry::get(display)?;
                pointer_display = Some(u64::from(geometry.id));
                selected_display = None;
                let allocated: Allocated<Object> =
                    unsafe { msg_send![class!(SCContentFilter), alloc] };
                let filter: Option<Retained<Object>> =
                    unsafe { msg_send![allocated, initWithDesktopIndependentWindow: &*window] };
                (
                    filter.ok_or("Cannot create a native window-only capture filter")?,
                    (frame.size.width * geometry.scale_x).round() as u32,
                    (frame.size.height * geometry.scale_y).round() as u32,
                    None,
                )
            }
            RecordingTarget::Display(id) => {
                let display = displays
                    .iter()
                    .find(|display| {
                        let native_id: u32 = unsafe { msg_send![&***display, displayID] };
                        u64::from(native_id) == id
                    })
                    .ok_or("The selected display is no longer available")?;
                let geometry = DisplayGeometry::get(display)?;
                selected_display = Some(geometry.id);
                let (filter, notes) = display_filter(display, &content)?;
                applied_notes = notes;
                (filter, geometry.pixels.width, geometry.pixels.height, None)
            }
            RecordingTarget::Region(region) => {
                let matches: Vec<_> = displays
                    .iter()
                    .filter_map(|display| {
                        DisplayGeometry::get(display)
                            .ok()
                            .filter(|geometry| geometry.contains(region))
                            .map(|geometry| (display, geometry))
                    })
                    .collect();
                if matches.len() != 1 {
                    return Err("The recording region must fit one unambiguous display; cross-display and mixed-scale regions are not supported".into());
                }
                let (display, geometry) = matches[0];
                selected_display = Some(geometry.id);
                let (filter, notes) = display_filter(display, &content)?;
                applied_notes = notes;
                (
                    filter,
                    region.width,
                    region.height,
                    Some(geometry.source_rect(region)),
                )
            }
        };
        if width < 2 || height < 2 || width > 16384 || height > 16384 {
            return Err("The selected capture target has unsupported dimensions".into());
        }
        let configuration = video_configuration(width, height, options.fps, source_rect)?;
        let pointer_geometry = Arc::new(PointerGeometry {
            target: options.target.clone(),
            fallback_display: pointer_display,
            mappings: crate::screen_capture::displays()?,
        });
        let _clicks = if sink.controls.clicks {
            Some(pointer::ClickOwner::start(
                sink.clone(),
                pointer_geometry.clone(),
            )?)
        } else {
            None
        };
        let mut video = StreamOwner::new(&filter, &configuration, sink.clone(), false)?;
        let mut audio = if options.system_audio {
            let result = (|| {
                let display = displays
                    .first()
                    .ok_or("No active display for system audio")?;
                let (filter, _) = display_filter(display, &content)?;
                let configuration = video_configuration(64, 64, 1, None)?;
                unsafe {
                    let _: () = msg_send![&*configuration, setCapturesAudio: Bool::YES];
                    let _: () =
                        msg_send![&*configuration, setExcludesCurrentProcessAudio: Bool::YES];
                    let _: () = msg_send![&*configuration, setSampleRate: 48000isize];
                    let _: () = msg_send![&*configuration, setChannelCount: 2isize];
                }
                StreamOwner::new(&filter, &configuration, sink.clone(), true)
            })();
            match result {
                Ok(stream) => Some(stream),
                Err(error) => {
                    sink.audio_unavailable(error);
                    None
                }
            }
        } else {
            None
        };
        let mut source_error = None;
        let mut notes_ids = applied_notes;
        let mut notes_update: Option<(std::time::Instant, mpsc::Receiver<ContentResult>)> = None;
        let mut notes_install: Option<(
            std::time::Instant,
            Vec<u64>,
            mpsc::Receiver<Result<(), String>>,
        )> = None;
        let mut window_poll = 0u32;
        while !sink.is_stopping() {
            thread::sleep(Duration::from_millis(25));
            if sink.is_stopping() {
                break;
            }
            if let Some((started, ids, completion)) = &notes_install {
                if started.elapsed() > Duration::from_secs(30) {
                    return Err("Visible Notes filter installation timed out".into());
                }
                match completion.try_recv() {
                    Ok(result) => {
                        result?;
                        notes_ids = ids.clone();
                        notes_install = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Err("Visible Notes filter installation failed".into());
                    }
                }
            }
            if let Some((started, pending)) = &notes_update {
                if started.elapsed() > Duration::from_secs(30) {
                    return Err("Visible Notes capture policy refresh timed out".into());
                }
                match pending.try_recv() {
                    Ok(ContentResult(result)) => {
                        notes_update = None;
                        let content = result?;
                        if let Some(id) = selected_display {
                            let display = objects(&content, "displays")
                                .into_iter()
                                .find(|display| {
                                    let native_id: u32 =
                                        unsafe { msg_send![&**display, displayID] };
                                    native_id == id
                                })
                                .ok_or("The recorded display was disconnected")?;
                            let (filter, included_ids) = display_filter(&display, &content)?;
                            notes_install = Some((
                                std::time::Instant::now(),
                                included_ids,
                                video.update_filter(&filter),
                            ));
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Err("Visible Notes capture policy refresh failed".into());
                    }
                }
            }
            if sink.controls.cursor {
                sample_pointer(&sink, &pointer_geometry)?;
            }
            if audio.as_ref().is_some_and(|stream| {
                stream
                    .receiver
                    .ivars()
                    .sample_failed
                    .load(Ordering::Acquire)
            }) {
                if let Some(mut stream) = audio.take() {
                    let _ = stream.stop();
                }
            }
            window_poll += 1;
            if window_poll >= 40 {
                window_poll = 0;
                if selected_display.is_some()
                    && notes_update.is_none()
                    && notes_install.is_none()
                    && notes_ids != crate::screen_capture::visible_notes_window_ids()?
                {
                    notes_update = Some((std::time::Instant::now(), shareable_content_request()));
                }
                if selected_display
                    .is_some_and(|display| unsafe { CGDisplayIsActive(display) } == 0)
                {
                    source_error = Some("The recorded display was disconnected".into());
                    break;
                }
                if let RecordingTarget::Window(id) = options.target.clone() {
                    let windows =
                        RetainedCF(unsafe { CGWindowListCopyWindowInfo(1 << 3, id as u32) });
                    if windows.0.is_null() || unsafe { CFArrayGetCount(windows.0) } == 0 {
                        source_error = Some("The recorded window was closed".into());
                        break;
                    }
                }
            }
        }
        let video_stop = video.stop();
        if let Some(audio) = &mut audio {
            if let Err(error) = audio.stop() {
                sink.audio_unavailable(error);
            }
        }
        if let Some(error) = source_error {
            return Err(error);
        }
        video_stop
    })
}

struct PixelLock(*mut c_void);
impl Drop for PixelLock {
    fn drop(&mut self) {
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, 1) };
    }
}
fn video_sample(sample: SampleBuffer, sink: &NativeSink) -> Result<(), String> {
    if sample.is_null() || !unsafe { CMSampleBufferIsValid(sample) } {
        return Ok(());
    }
    let attachments = unsafe { CMSampleBufferGetSampleAttachmentsArray(sample, false) };
    if attachments.is_null() || unsafe { CFArrayGetCount(attachments) } < 1 {
        return Ok(());
    }
    let metadata = unsafe { CFArrayGetValueAtIndex(attachments, 0) };
    if metadata.is_null() {
        return Ok(());
    }
    let status = unsafe { CFDictionaryGetValue(metadata, SCStreamFrameInfoStatus) };
    let mut value = -1i64;
    let has_status = !status.is_null()
        && unsafe { CFNumberGetValue(status, 4, (&mut value as *mut i64).cast()) } != 0;
    if !has_status || value != 0 {
        return Ok(());
    }
    let buffer = unsafe { CMSampleBufferGetImageBuffer(sample) };
    if buffer.is_null() {
        return Ok(());
    }
    if unsafe { CVPixelBufferGetPixelFormatType(buffer) } != BGRA {
        return Err("ScreenCaptureKit returned a non-BGRA frame".into());
    }
    if unsafe { CVPixelBufferLockBaseAddress(buffer, 1) } != 0 {
        return Err("Cannot lock native recording frame".into());
    }
    let _lock = PixelLock(buffer);
    let width = unsafe { CVPixelBufferGetWidth(buffer) };
    let height = unsafe { CVPixelBufferGetHeight(buffer) };
    let stride = unsafe { CVPixelBufferGetBytesPerRow(buffer) };
    let base = unsafe { CVPixelBufferGetBaseAddress(buffer) };
    let row = width
        .checked_mul(4)
        .ok_or("Native frame dimensions overflow")?;
    let length = row
        .checked_mul(height)
        .ok_or("Native frame dimensions overflow")?;
    if width < 2 || height < 2 || width > 16384 || height > 16384 || stride < row || base.is_null()
    {
        return Err("Invalid native recording frame layout".into());
    }
    let mut bgra = sink.frame_buffer(length);
    for y in 0..height {
        // The pixel buffer stays locked through this copy. Skip row padding.
        bgra.extend_from_slice(unsafe { slice::from_raw_parts(base.add(y * stride), row) });
    }
    drop(_lock);
    sink.submit_video(width as u32, height as u32, bgra)
}
struct RetainedCF(*const c_void);
impl Drop for RetainedCF {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}
fn numeric_host_time(time: CMTime) -> Option<Duration> {
    if time.flags & 1 == 0
        || time.flags & (4 | 8 | 16) != 0
        || time.epoch != 0
        || time.value < 0
        || time.timescale <= 0
    {
        return None;
    }
    let value = time.value as u64;
    let scale = time.timescale as u64;
    Some(Duration::new(
        value / scale,
        ((value % scale) * 1_000_000_000 / scale) as u32,
    ))
}
fn audio_sample(stream: &Object, sample: SampleBuffer, sink: &NativeSink) -> Result<(), String> {
    let received_at = sink.elapsed();
    if sample.is_null() || !unsafe { CMSampleBufferIsValid(sample) } {
        return Ok(());
    }
    let frames = usize::try_from(unsafe { CMSampleBufferGetNumSamples(sample) })
        .map_err(|_| "Invalid system-audio frame count")?;
    if frames == 0 {
        return Ok(());
    }
    let presentation = unsafe { CMSampleBufferGetPresentationTimeStamp(sample) };
    let stream_clock: *mut OpaqueClock = unsafe { msg_send![stream, synchronizationClock] };
    let host_clock = unsafe { CMClockGetHostTimeClock() };
    let native_start = if host_clock.is_null() || stream_clock.is_null() {
        None
    } else {
        numeric_host_time(unsafe {
            CMSyncConvertTime(presentation, stream_clock.cast(), host_clock)
        })
        .zip(numeric_host_time(unsafe { CMClockGetTime(host_clock) }))
        .map(|(first, now)| sink.timestamp_from_host(first, now))
    };
    let description = unsafe { CMSampleBufferGetFormatDescription(sample) };
    if description.is_null() {
        return Err("System-audio sample has no format description".into());
    }
    let basic = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(description).as_ref() }
        .ok_or("System-audio sample has no PCM format")?;
    if basic.format_id != LINEAR_PCM
        || basic.flags & 2 != 0
        || basic.channels == 0
        || basic.channels > 32
        || !basic.sample_rate.is_finite()
        || basic.sample_rate < 8000.0
        || basic.sample_rate > 384000.0
    {
        return Err("Unsupported ScreenCaptureKit system-audio format".into());
    }
    let first_sample_at = native_start.unwrap_or_else(|| {
        received_at.saturating_sub(Duration::from_secs_f64(frames as f64 / basic.sample_rate))
    });
    let sample_format = match (
        basic.flags & 1 != 0,
        basic.flags & 4 != 0,
        basic.bits_per_channel,
    ) {
        (true, _, 32) => AudioSampleFormat::F32,
        (false, true, 16) => AudioSampleFormat::I16,
        (false, true, 32) => AudioSampleFormat::I32,
        (false, false, 8) => AudioSampleFormat::U8,
        _ => return Err("Unsupported system-audio PCM sample representation".into()),
    };
    let format = AudioFormat {
        sample_rate: basic.sample_rate.round() as u32,
        channels: basic.channels as u16,
        sample_format,
    };
    sink.configure_audio(format)
        .inspect_err(|error| sink.fail(error.clone()))?;
    let mut needed = 0usize;
    unsafe {
        CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sample,
            &mut needed,
            ptr::null_mut(),
            0,
            ptr::null(),
            ptr::null(),
            0,
            ptr::null_mut(),
        )
    };
    if needed < 8 + mem::size_of::<AudioBuffer>() || needed > 64 * 1024 {
        return Err("Invalid system-audio buffer list size".into());
    }
    let mut list = vec![0usize; needed.div_ceil(mem::size_of::<usize>())];
    let mut block = RetainedCF(ptr::null());
    let status = unsafe {
        CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sample,
            &mut needed,
            list.as_mut_ptr().cast(),
            list.len() * mem::size_of::<usize>(),
            ptr::null(),
            ptr::null(),
            0,
            &mut block.0,
        )
    };
    if status != 0 {
        return Err(format!(
            "Cannot read ScreenCaptureKit system-audio samples ({status})"
        ));
    }
    let count = unsafe { *(list.as_ptr().cast::<u32>()) } as usize;
    if count == 0
        || count > 32
        || 8 + count * mem::size_of::<AudioBuffer>() > list.len() * mem::size_of::<usize>()
    {
        return Err("Invalid system-audio buffer count".into());
    }
    let buffers = unsafe {
        slice::from_raw_parts(
            list.as_ptr().cast::<u8>().add(8).cast::<AudioBuffer>(),
            count,
        )
    };
    let sample_bytes = (basic.bits_per_channel / 8) as usize;
    let expected_frame_bytes = sample_bytes
        * if basic.flags & 32 == 0 {
            basic.channels as usize
        } else {
            1
        };
    if basic.bytes_per_frame as usize != expected_frame_bytes {
        return Err("System-audio PCM samples are not tightly packed".into());
    }
    let length = frames
        .checked_mul(basic.channels as usize)
        .and_then(|value| value.checked_mul(sample_bytes))
        .ok_or("System-audio packet overflow")?;
    if length > 16 * 1024 * 1024 {
        return Err("System-audio packet exceeds bounded buffer limit".into());
    }
    let mut packed = Vec::with_capacity(length);
    if basic.flags & 32 == 0 {
        if count != 1
            || buffers[0].channels != basic.channels
            || (buffers[0].bytes as usize) < length
            || buffers[0].data.is_null()
        {
            return Err("Invalid interleaved system-audio layout".into());
        }
        packed.extend_from_slice(unsafe { slice::from_raw_parts(buffers[0].data, length) });
    } else {
        if count != basic.channels as usize
            || buffers.iter().any(|buffer| {
                buffer.channels != 1
                    || buffer.data.is_null()
                    || (buffer.bytes as usize) < frames * sample_bytes
            })
        {
            return Err("Invalid planar system-audio layout".into());
        }
        for frame in 0..frames {
            for buffer in buffers {
                packed.extend_from_slice(unsafe {
                    slice::from_raw_parts(buffer.data.add(frame * sample_bytes), sample_bytes)
                });
            }
        }
    }
    drop(block);
    sink.submit_audio(first_sample_at, packed)
        .inspect_err(|error| sink.fail(error.clone()))
}

#[cfg(test)]
mod coordinate_tests {
    use super::*;
    use crate::screen_capture::{DisplayMapping, LogicalRect, PixelRect};

    #[test]
    fn native_audio_pts_keeps_host_epoch_and_rejects_nonnumeric_times() {
        let time = CMTime {
            value: 40,
            timescale: 1000,
            flags: 1,
            epoch: 0,
        };
        assert_eq!(numeric_host_time(time), Some(Duration::from_millis(40)));
        assert_eq!(numeric_host_time(CMTime { flags: 0, ..time }), None);
        assert_eq!(
            numeric_host_time(CMTime {
                flags: 1 | 16,
                ..time
            }),
            None
        );
        assert_eq!(numeric_host_time(CMTime { epoch: 1, ..time }), None);
    }

    #[test]
    fn mixed_retina_region_uses_screenshot_atlas_origin_and_native_local_scale() {
        let mapping = DisplayMapping {
            id: 2,
            logical: LogicalRect {
                x: 1440.,
                y: 0.,
                width: 1920.,
                height: 1080.,
            },
            physical: PixelRect {
                x: 2880,
                y: 0,
                width: 1920,
                height: 1080,
            },
            scale_x: 1.,
            scale_y: 1.,
        };
        let geometry = DisplayGeometry::from_mapping(&mapping).unwrap();
        let (x, y) = mapping.logical_to_physical(1560., 40.).unwrap();
        let region = CaptureRect {
            x,
            y,
            width: 600,
            height: 300,
        };
        assert_eq!((x, y), (3000, 40));
        assert_eq!(geometry.pixels.x, mapping.physical.x);
        assert!(geometry.contains(region));
        let source = geometry.source_rect(region);
        assert_eq!(
            (
                source.origin.x,
                source.origin.y,
                source.size.width,
                source.size.height
            ),
            (120., 40., 600., 300.)
        );
    }

    #[test]
    fn negative_atlas_origin_round_trips_without_multiplying_global_position_by_local_scale() {
        let mapping = DisplayMapping {
            id: 3,
            logical: LogicalRect {
                x: -1920.,
                y: -200.,
                width: 1920.,
                height: 1080.,
            },
            physical: PixelRect {
                x: -3840,
                y: -400,
                width: 1920,
                height: 1080,
            },
            scale_x: 1.,
            scale_y: 1.,
        };
        let geometry = DisplayGeometry::from_mapping(&mapping).unwrap();
        let (x, y) = mapping.logical_to_physical(-1820., -100.).unwrap();
        let region = CaptureRect {
            x,
            y,
            width: 500,
            height: 200,
        };
        assert!(geometry.contains(region));
        let source = geometry.source_rect(region);
        assert_eq!(
            (
                source.origin.x,
                source.origin.y,
                source.size.width,
                source.size.height
            ),
            (100., 100., 500., 200.)
        );
        assert_eq!(mapping.physical_to_logical(x, y), Some((-1820., -100.)));
    }
}

struct PointerGeometry {
    target: RecordingTarget,
    fallback_display: Option<u64>,
    mappings: Vec<crate::screen_capture::DisplayMapping>,
}
fn sample_pointer(sink: &NativeSink, geometry: &PointerGeometry) -> Result<(), String> {
    let event = unsafe { CGEventCreate(ptr::null()) };
    if event.is_null() {
        return Err("Cannot read the native pointer track".into());
    }
    let location = unsafe { CGEventGetLocation(event) };
    unsafe { CFRelease(event) };
    sample_pointer_at(sink, geometry, location, None)
}
fn sample_pointer_at(
    sink: &NativeSink,
    geometry: &PointerGeometry,
    location: NSPoint,
    buttons: Option<u8>,
) -> Result<(), String> {
    let mappings = &geometry.mappings;
    let mapping = mappings.iter().find(|m| {
        location.x >= m.logical.x
            && location.y >= m.logical.y
            && location.x < m.logical.x + m.logical.width
            && location.y < m.logical.y + m.logical.height
    });
    let Some(mapping) = mapping else {
        return match buttons {
            Some(buttons) => sink.submit_pointer(0, 0, false, buttons),
            None => sink.submit_cursor(0, 0, false),
        };
    };
    let x = f64::from(mapping.physical.x) + (location.x - mapping.logical.x) * mapping.scale_x;
    let y = f64::from(mapping.physical.y) + (location.y - mapping.logical.y) * mapping.scale_y;
    let bounds = match &geometry.target {
        RecordingTarget::Region(r) => *r,
        RecordingTarget::Display(id) => {
            let display = mappings
                .iter()
                .find(|m| m.id == *id)
                .ok_or("Pointer display unavailable")?;
            CaptureRect {
                x: display.physical.x,
                y: display.physical.y,
                width: display.physical.width,
                height: display.physical.height,
            }
        }
        RecordingTarget::Window(id) => {
            let rect = crate::screen_capture::window_logical_bounds(*id)?;
            let overlap = |m: &&crate::screen_capture::DisplayMapping| {
                let w = (rect.x + rect.width).min(m.logical.x + m.logical.width)
                    - rect.x.max(m.logical.x);
                let h = (rect.y + rect.height).min(m.logical.y + m.logical.height)
                    - rect.y.max(m.logical.y);
                w.max(0.) * h.max(0.)
            };
            let display = mappings
                .iter()
                .filter(|m| overlap(m) > 0.)
                .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
                .or_else(|| {
                    mappings
                        .iter()
                        .find(|m| Some(m.id) == geometry.fallback_display)
                })
                .or_else(|| mappings.first())
                .ok_or("Pointer session display unavailable")?;
            CaptureRect {
                x: (f64::from(display.physical.x) + (rect.x - display.logical.x) * display.scale_x)
                    .floor() as i32,
                y: (f64::from(display.physical.y) + (rect.y - display.logical.y) * display.scale_y)
                    .floor() as i32,
                width: (rect.width * display.scale_x).round() as u32,
                height: (rect.height * display.scale_y).round() as u32,
            }
        }
    };
    let x = x.round() as i32 - bounds.x;
    let y = y.round() as i32 - bounds.y;
    let visible = x >= 0
        && y >= 0
        && i64::from(x) < i64::from(bounds.width)
        && i64::from(y) < i64::from(bounds.height);
    match buttons {
        Some(buttons) => sink.submit_pointer(x, y, visible, buttons),
        None => sink.submit_cursor(x, y, visible),
    }
}

pub(super) fn pointer_permission() -> bool {
    pointer::permitted()
}
pub(super) fn request_pointer_permission() -> bool {
    pointer::request_permission()
}
