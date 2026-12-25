//! GPUI captures the HWND on mouse down but doesn't report capture loss.
use super::*;
use std::cell::Cell;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture},
        Shell::*,
        WindowsAndMessaging::*,
    },
};

pub(super) struct Capture {
    hwnd: HWND,
    watch: Rc<Watch>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Dragging,
    Released,
    Cancelled,
}
struct Watch {
    state: Cell<State>,
    view: WeakEntity<CaptureEditor>,
    app: AsyncApp,
}

impl Capture {
    pub(super) fn observe(w: &Window, cx: &Context<CaptureEditor>) -> Option<Self> {
        let hwnd = native::hwnd(w).ok()?;
        if unsafe { GetCapture() } != hwnd {
            return None;
        }
        let watch = Rc::new(Watch {
            state: Cell::new(State::Dragging),
            view: cx.weak_entity(),
            app: cx.to_async(),
        });
        // One reference belongs to the subclass until it is detached. The
        // pointer also identifies this drag if cancellation arrives late.
        let id = Rc::into_raw(watch.clone()) as usize;
        if !unsafe { SetWindowSubclass(hwnd, Some(event), id, 0) }.as_bool() {
            drop(unsafe { Rc::from_raw(id as *const Watch) });
            return None;
        }
        Some(Self { hwnd, watch })
    }
    pub(super) fn lost(&self) -> bool {
        self.watch.state.get() == State::Cancelled
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if self.watch.state.get() == State::Dragging
            && detach(self.hwnd, Rc::as_ptr(&self.watch) as usize).is_some()
            && unsafe { GetCapture() } == self.hwnd
        {
            let _ = unsafe { ReleaseCapture() };
        }
    }
}

fn detach(hwnd: HWND, id: usize) -> Option<Rc<Watch>> {
    unsafe { RemoveWindowSubclass(hwnd, Some(event), id) }
        .as_bool()
        .then(|| unsafe { Rc::from_raw(id as *const Watch) })
}

unsafe extern "system" fn event(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // ReleaseCapture runs *inside* GPUI's WM_LBUTTONUP, before it delivers
    // the final coordinates. Disarm first so this release commits the pan.
    if matches!(
        msg,
        WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE | WM_NCDESTROY
    ) && let Some(watch) = detach(hwnd, id)
    {
        if msg == WM_LBUTTONUP {
            watch.state.set(State::Released);
            return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
        }

        watch.state.set(State::Cancelled);
        let mut app = watch.app.clone();
        let executor = app.foreground_executor().clone();
        executor
            .spawn(async move {
                let _ = watch.view.update(&mut app, |v, cx| {
                    if v.viewer
                        .capture
                        .as_ref()
                        .is_some_and(|c| Rc::ptr_eq(&c.watch, &watch))
                    {
                        v.viewer.cancel();
                        cx.notify();
                    }
                });
            })
            .detach();
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
