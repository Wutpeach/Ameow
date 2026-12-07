use super::{NSPoint, NativeSink, PointerGeometry, c_void, ptr};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

type Native = *const c_void;
type Callback = unsafe extern "C" fn(Native, u32, Native, *mut c_void) -> Native;
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGEventTapCreate(
        location: u32,
        placement: u32,
        options: u32,
        events: u64,
        callback: Callback,
        context: *mut c_void,
    ) -> Native;
    fn CGEventTapEnable(tap: Native, enabled: bool);
    fn CGEventGetLocation(event: Native) -> NSPoint;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Native;
    fn CFMachPortCreateRunLoopSource(allocator: Native, port: Native, order: isize) -> Native;
    fn CFMachPortInvalidate(port: Native);
    fn CFRunLoopGetCurrent() -> Native;
    fn CFRunLoopAddSource(run_loop: Native, source: Native, mode: Native);
    fn CFRunLoopRemoveSource(run_loop: Native, source: Native, mode: Native);
    fn CFRunLoopRunInMode(mode: Native, seconds: f64, return_after_source: bool) -> i32;
    fn CFRelease(value: Native);
}

pub(super) fn permitted() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}
pub(super) fn request_permission() -> bool {
    unsafe { CGRequestListenEventAccess() }
}

struct Event {
    location: NSPoint,
    button: u8,
    down: bool,
}
struct CallbackState {
    sender: mpsc::SyncSender<Event>,
    failed: Arc<AtomicBool>,
}
unsafe extern "C" fn event_callback(
    proxy: Native,
    kind: u32,
    event: Native,
    context: *mut c_void,
) -> Native {
    let _ = proxy;
    if context.is_null() || event.is_null() {
        return event;
    }
    let state = unsafe { &*(context as *const CallbackState) };
    let (button, down) = match kind {
        1 => (1, true),
        2 => (1, false),
        3 => (2, true),
        4 => (2, false),
        25 => (4, true),
        26 => (4, false),
        _ => {
            state.failed.store(true, Ordering::Release);
            return event;
        }
    };
    let location = unsafe { CGEventGetLocation(event) };
    if state
        .sender
        .try_send(Event {
            location,
            button,
            down,
        })
        .is_err()
    {
        state.failed.store(true, Ordering::Release);
    }
    event
}

pub(super) struct ClickOwner {
    stop: Arc<AtomicBool>,
    owner: Option<JoinHandle<()>>,
}
impl ClickOwner {
    pub fn start(sink: Arc<NativeSink>, geometry: Arc<PointerGeometry>) -> Result<Self, String> {
        if !permitted() {
            return Err("Mouse click capture requires Input Monitoring access. Allow Ameow in System Settings, then retry".into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let (ready, result) = mpsc::sync_channel(1);
        let owner = thread::Builder::new().name("recording-mouse-events".into()).spawn(move || {
            let (sender, events) = mpsc::sync_channel(1024);
            let failed = Arc::new(AtomicBool::new(false));
            let mut state = Box::new(CallbackState { sender, failed: failed.clone() });
            let mask = [1, 2, 3, 4, 25, 26].into_iter().fold(0u64, |mask, kind| mask | (1 << kind));
            let tap = unsafe { CGEventTapCreate(1, 0, 1, mask, event_callback, &mut *state as *mut _ as *mut c_void) };
            if tap.is_null() { let _ = ready.send(Err("Cannot create native mouse event capture. Check Input Monitoring permission".to_string())); return; }
            let source = unsafe { CFMachPortCreateRunLoopSource(ptr::null(), tap, 0) };
            if source.is_null() { unsafe { CFMachPortInvalidate(tap); CFRelease(tap); } let _ = ready.send(Err("Cannot create mouse event run loop".to_string())); return; }
            let run_loop = unsafe { CFRunLoopGetCurrent() };
            unsafe { CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode); CGEventTapEnable(tap, true); }
            let _ = ready.send(Ok(()));
            let mut buttons = 0;
            while !done.load(Ordering::Acquire) && !sink.is_stopping() {
                unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true); }
                while let Ok(event) = events.try_recv() {
                    if event.down { buttons |= event.button; } else { buttons &= !event.button; }
                    if let Err(error) = super::sample_pointer_at(&sink, &geometry, event.location, Some(buttons)) { sink.fail(error); }
                }
                if failed.load(Ordering::Acquire) { sink.fail("Native mouse event capture stopped or its bounded queue overflowed".into()); break; }
            }
            unsafe { CGEventTapEnable(tap, false); CFRunLoopRemoveSource(run_loop, source, kCFRunLoopDefaultMode); CFMachPortInvalidate(tap); CFRelease(source); CFRelease(tap); }
            drop(state);
        }).map_err(|e| e.to_string())?;
        let owner = Self {
            stop,
            owner: Some(owner),
        };
        match result.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => Ok(owner),
            Ok(Err(error)) => {
                drop(owner);
                Err(error)
            }
            Err(error) => {
                drop(owner);
                Err(format!("Start mouse capture: {error}"))
            }
        }
    }
}
impl Drop for ClickOwner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}
