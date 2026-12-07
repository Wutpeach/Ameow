use super::{CaptureRect, NativeSink, RecordingTarget, rectangle};
use std::{
    cell::RefCell,
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON},
        WindowsAndMessaging::{
            CURSOR_SHOWING, CURSORINFO, CallNextHookEx, DispatchMessageW, GetCursorInfo, MSG,
            MSLLHOOKSTRUCT, PM_REMOVE, PeekMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
            WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
            WM_RBUTTONDOWN, WM_RBUTTONUP,
        },
    },
};

struct PointerContext {
    sink: Arc<NativeSink>,
    target: RecordingTarget,
    bounds: CaptureRect,
    buttons: u8,
    pending: std::collections::VecDeque<(i32, i32, u8)>,
}
thread_local! { static CONTEXT: RefCell<Option<PointerContext>> = const { RefCell::new(None) }; }

impl PointerContext {
    fn sample(&self, x: i32, y: i32, shown: bool) -> Result<(), String> {
        let bounds = if let RecordingTarget::Window(id) = self.target {
            let mut rect = RECT::default();
            unsafe {
                DwmGetWindowAttribute(
                    HWND(id as usize as *mut _),
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    &mut rect as *mut _ as *mut _,
                    size_of::<RECT>() as u32,
                )
            }
            .map_err(|e| format!("Read pointer window bounds: {e}"))?;
            rectangle(rect).ok_or("Invalid pointer window bounds")?
        } else {
            self.bounds
        };
        let x = x.saturating_sub(bounds.x);
        let y = y.saturating_sub(bounds.y);
        let visible = shown
            && x >= 0
            && y >= 0
            && i64::from(x) < i64::from(bounds.width)
            && i64::from(y) < i64::from(bounds.height);
        self.sink.submit_pointer(x, y, visible, self.buttons)
    }
    fn poll(&mut self) -> Result<(), String> {
        let mut cursor = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetCursorInfo(&mut cursor) }.map_err(|e| format!("Read pointer track: {e}"))?;
        self.buttons = 0;
        if self.sink.controls.clicks {
            for (index, key) in [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().enumerate() {
                if unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0 {
                    self.buttons |= 1 << index;
                }
            }
        }
        self.sample(
            cursor.ptScreenPos.x,
            cursor.ptScreenPos.y,
            cursor.flags == CURSOR_SHOWING,
        )
    }
}

unsafe extern "system" fn mouse_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && data.0 != 0 {
        let _ = std::panic::catch_unwind(|| {
            CONTEXT.with(|context| {
                if let Some(context) = context.borrow_mut().as_mut() {
                    let (mask, pressed) = match message.0 as u32 {
                        WM_LBUTTONDOWN => (1, true),
                        WM_LBUTTONUP => (1, false),
                        WM_RBUTTONDOWN => (2, true),
                        WM_RBUTTONUP => (2, false),
                        WM_MBUTTONDOWN => (4, true),
                        WM_MBUTTONUP => (4, false),
                        _ => (0, false),
                    };
                    if pressed {
                        context.buttons |= mask;
                    } else {
                        context.buttons &= !mask;
                    }
                    if mask != 0 {
                        let event = unsafe { &*(data.0 as *const MSLLHOOKSTRUCT) };
                        if context.pending.len() < 4096 {
                            context
                                .pending
                                .push_back((event.pt.x, event.pt.y, context.buttons));
                        } else {
                            context
                                .sink
                                .fail("Native mouse event queue overflow".into());
                        }
                    }
                }
            })
        });
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

pub(super) struct PointerOwner {
    stop: Arc<AtomicBool>,
    owner: Option<JoinHandle<()>>,
}
impl PointerOwner {
    pub fn start(
        sink: Arc<NativeSink>,
        target: RecordingTarget,
        bounds: CaptureRect,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let (ready, result) = mpsc::sync_channel(1);
        let owner = thread::Builder::new()
            .name("recording-pointer-events".into())
            .spawn(move || {
                CONTEXT.with(|context| {
                    *context.borrow_mut() = Some(PointerContext {
                        sink: sink.clone(),
                        target,
                        bounds,
                        buttons: 0,
                        pending: Default::default(),
                    });
                });
                let hook = if sink.controls.clicks {
                    match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0) } {
                        Ok(hook) => Some(hook),
                        Err(error) => {
                            let _ = ready
                                .send(Err(format!("Cannot capture native mouse events: {error}")));
                            return;
                        }
                    }
                } else {
                    None
                };
                let _ = ready.send(Ok(()));
                while !done.load(Ordering::Acquire) && !sink.is_stopping() {
                    let mut message = MSG::default();
                    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                        unsafe { DispatchMessageW(&message) };
                    }
                    CONTEXT.with(|context| {
                        if let Some(context) = context.borrow_mut().as_mut() {
                            while let Some((x, y, buttons)) = context.pending.pop_front() {
                                context.buttons = buttons;
                                if let Err(error) = context.sample(x, y, true) {
                                    sink.fail(error);
                                }
                            }
                            if sink.controls.cursor {
                                if let Err(error) = context.poll() {
                                    sink.fail(error);
                                }
                            }
                        }
                    });
                    thread::sleep(Duration::from_millis(5));
                }
                if let Some(hook) = hook {
                    let _ = unsafe { UnhookWindowsHookEx(hook) };
                }
                CONTEXT.with(|context| {
                    context.borrow_mut().take();
                });
            })
            .map_err(|e| e.to_string())?;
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
                Err(format!("Native pointer capture unavailable: {error}"))
            }
        }
    }
}
impl Drop for PointerOwner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}
