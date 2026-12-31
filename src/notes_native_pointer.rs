use super::super::NotesWindow;
use gpui::*;
use std::{cell::Cell, rc::Rc};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const SUBCLASS: usize = 0x414D4E54;
const POPUP_PRESS_SUBCLASS: usize = 0x414D4E55;
const WM_MOUSELEAVE: u32 = 0x02A3;

pub(in crate::notes_window) struct Pointer {
    inside: Cell<bool>,
    tracking_nonclient: Cell<Option<bool>>,
    drag: Cell<Option<Bounds<Pixels>>>,
    movement: Cell<MoveLoop>,
    defer_moves: Cell<bool>,
    releasing_button: Cell<bool>,
    cancelled_press: Cell<bool>,
    changed: Box<dyn Fn(bool, bool)>,
}

#[derive(Clone, Copy, Default)]
enum MoveLoop {
    #[default]
    Idle,
    Entered,
    Moving(Option<LPARAM>),
}

#[derive(Debug, PartialEq)]
enum MoveAction {
    Pass,
    Defer,
    Flush(LPARAM),
}

impl MoveLoop {
    // Windows moves the HWND and the shadow follows WM_WINDOWPOSCHANGED.
    // GPUI refreshes the entire editor on every WM_MOVE, even at fixed size.
    fn handle(state: &Cell<Self>, message: u32, lp: LPARAM, draggable: bool) -> MoveAction {
        match message {
            WM_ENTERSIZEMOVE => state.set(Self::Entered),
            WM_MOVING if draggable && matches!(state.get(), Self::Entered) => {
                state.set(Self::Moving(None));
            }
            WM_MOVE if matches!(state.get(), Self::Moving(_)) => {
                if !draggable {
                    state.set(Self::Idle);
                    return MoveAction::Pass;
                }
                state.set(Self::Moving(Some(lp)));
                return MoveAction::Defer;
            }
            WM_EXITSIZEMOVE | WM_CANCELMODE | WM_SIZE | WM_DPICHANGED | WM_SHOWWINDOW | WM_CLOSE => {
                if let Self::Moving(Some(origin)) = state.take() {
                    return MoveAction::Flush(origin);
                }
            }
            _ => {}
        }
        MoveAction::Pass
    }
}

struct PopupPress {
    app: AsyncApp,
    window: AnyWindowHandle,
    releasing: Cell<bool>,
    cancelled: Cell<bool>,
    resetting: Cell<bool>,
}

pub(super) fn install_popup_press(w: &Window, cx: &App) {
    let press = Rc::new(PopupPress {
        app: cx.to_async(),
        window: w.window_handle(),
        releasing: Cell::new(false),
        cancelled: Cell::new(false),
        resetting: Cell::new(false),
    });
    let owner = Rc::into_raw(press);
    if !unsafe { SetWindowSubclass(super::handle(w), Some(popup_press), POPUP_PRESS_SUBCLASS, owner as usize) }.as_bool() {
        drop(unsafe { Rc::from_raw(owner) });
    }
}

unsafe extern "system" fn popup_press(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let owner = data as *const PopupPress;
    unsafe { Rc::increment_strong_count(owner) };
    let press = unsafe { Rc::from_raw(owner) };
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if press.resetting.get() {
                return LRESULT(0);
            }
            press.cancelled.set(false);
        }
        WM_LBUTTONUP if press.cancelled.get() => return LRESULT(0),
        WM_LBUTTONUP => {
            let previous = press.releasing.replace(true);
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            press.releasing.set(previous);
            return result;
        }
        WM_CANCELMODE | WM_CAPTURECHANGED if !press.releasing.get() => {
            press.cancelled.set(true);
            if !press.resetting.replace(true) {
                let mut app = press.app.clone();
                let executor = app.foreground_executor().clone();
                let press = press.clone();
                executor.spawn(async move {
                    let _ = press.window.update(&mut app, |_, w, cx| {
                        // GPUI clears its pressed and pending-click states in the MouseUp capture
                        // phase. An out-of-window point clears both without activating a control.
                        w.dispatch_event(MouseUpEvent {
                            button: MouseButton::Left,
                            position: point(px(-1.), px(-1.)),
                            modifiers: w.modifiers(),
                            click_count: 1,
                        }.to_platform_input(), cx);
                    });
                    press.resetting.set(false);
                }).detach();
            }
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(popup_press), id) };
            drop(unsafe { Rc::from_raw(owner) });
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

impl Pointer {
    pub(in crate::notes_window) fn install(
        w: &Window,
        cx: &mut Context<NotesWindow>,
    ) -> Option<Rc<Self>> {
        let app = cx.to_async();
        let executor = app.foreground_executor().clone();
        let view = cx.weak_entity();
        let window = w.window_handle();
        let pointer = Rc::new(Self {
            inside: Cell::new(false),
            tracking_nonclient: Cell::new(None),
            drag: Cell::new(None),
            movement: Cell::default(),
            defer_moves: Cell::new(false),
            releasing_button: Cell::new(false),
            cancelled_press: Cell::new(false),
            changed: Box::new(move |inside, cancelled| {
                let mut app = app.clone();
                let view = view.clone();
                executor
                    .spawn(async move {
                        let _ = window.update(&mut app, |_, _, cx| {
                            let _ =
                                view.update(cx, |v, cx| v.pointer_changed(inside, cancelled, cx));
                        });
                    })
                    .detach();
            }),
        });
        let owner = Rc::into_raw(pointer.clone());
        if unsafe {
            SetWindowSubclass(
                super::handle(w),
                Some(notes_pointer),
                SUBCLASS,
                owner as usize,
            )
        }
        .as_bool()
        {
            Some(pointer)
        } else {
            drop(unsafe { Rc::from_raw(owner) });
            eprintln!("Notes window pointer tracking could not be installed");
            None
        }
    }

    pub(in crate::notes_window) fn pending_origin(&self, scale: f32) -> Option<Point<Pixels>> {
        let MoveLoop::Moving(Some(lp)) = self.movement.get() else { return None };
        Some(point(px(lp.0 as i16 as f32 / scale), px((lp.0 >> 16) as i16 as f32 / scale)))
    }

    pub(in crate::notes_window) fn set_drag(&self, drag: Option<Bounds<Pixels>>, defer_moves: bool) {
        self.defer_moves.set(drag.is_some() && defer_moves);
        self.drag.set(drag);
    }

    pub(in crate::notes_window) fn begin_press(&self) {
        self.cancelled_press.set(false);
    }

    pub(in crate::notes_window) fn cancelled_press(&self) -> bool {
        self.cancelled_press.get()
    }

    fn update(&self, inside: bool, cancelled: bool) {
        if cancelled {
            self.cancelled_press.set(true);
        }
        if self.inside.replace(inside) != inside || cancelled {
            (self.changed)(inside, cancelled);
        }
    }
}

fn client_point(hwnd: HWND, mut pt: POINT) -> Option<POINT> {
    unsafe { ScreenToClient(hwnd, &mut pt) }
        .as_bool()
        .then_some(pt)
}

fn in_client(hwnd: HWND, pt: POINT) -> bool {
    let mut bounds = RECT::default();
    unsafe { GetClientRect(hwnd, &mut bounds) }.is_ok()
        && (0..bounds.right).contains(&pt.x)
        && (0..bounds.bottom).contains(&pt.y)
}

fn client_under_pointer(hwnd: HWND) -> bool {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.is_ok()
        && unsafe { WindowFromPoint(pt) } == hwnd
        && client_point(hwnd, pt).is_some_and(|pt| in_client(hwnd, pt))
}

unsafe extern "system" fn notes_pointer(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let pointer = unsafe { &*(data as *const Pointer) };
    let position = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    match message {
        WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
            let nonclient = message == WM_NCMOUSEMOVE;
            if pointer.tracking_nonclient.replace(Some(nonclient)) != Some(nonclient) {
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: if nonclient {
                        TME_LEAVE | TME_NONCLIENT
                    } else {
                        TME_LEAVE
                    },
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tracking) };
            }
            let client = if nonclient {
                client_point(hwnd, position)
            } else {
                Some(position)
            };
            pointer.update(client.is_some_and(|pt| in_client(hwnd, pt)), false);
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            if pointer.tracking_nonclient.get() == Some(message == WM_NCMOUSELEAVE) {
                pointer.tracking_nonclient.set(None);
            }
            // Crossing the custom caption generates a client/nonclient leave
            // even while the pointer is still over this window's client area.
            pointer.update(client_under_pointer(hwnd), false);
        }
        WM_LBUTTONUP => {
            // GPUI releases capture synchronously before dispatching an ordinary click.
            // A nested WM_CAPTURECHANGED here is part of that release, not cancellation.
            let owner = data as *const Pointer;
            unsafe { Rc::increment_strong_count(owner) };
            let pointer = unsafe { Rc::from_raw(owner) };
            let previous = pointer.releasing_button.replace(true);
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            pointer.releasing_button.set(previous);
            return result;
        }
        WM_CANCELMODE => pointer.update(client_under_pointer(hwnd), true),
        WM_CAPTURECHANGED if !pointer.releasing_button.get() => {
            pointer.update(client_under_pointer(hwnd), true);
        }
        WM_SHOWWINDOW if wp.0 == 0 => {
            pointer.tracking_nonclient.set(None);
            pointer.update(false, true);
        }
        WM_NCHITTEST => {
            let drag = pointer.drag.get();
            let hit = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            if !matches!(hit.0 as u32, HTCLIENT | HTCAPTION) {
                return hit;
            }
            let client = client_point(hwnd, position);
            let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
            let drag = drag.is_some_and(|bounds| {
                client.is_some_and(|pt| {
                    bounds.contains(&point(px(pt.x as f32 / scale), px(pt.y as f32 / scale)))
                })
            });
            return LRESULT(if drag { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(notes_pointer), id) };
            drop(unsafe { Rc::from_raw(data as *const Pointer) });
            return unsafe { DefSubclassProc(hwnd, message, wp, lp) };
        }
        _ => {}
    }
    match MoveLoop::handle(&pointer.movement, message, lp, pointer.defer_moves.get()) {
        MoveAction::Defer => return LRESULT(0),
        MoveAction::Flush(origin) => {
            // Deliver the last actual client origin, never reposition the HWND.
            unsafe { SendMessageW(hwnd, WM_MOVE, None, Some(origin)) };
        }
        MoveAction::Pass => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn notes_move_coalesces_only_native_moves_and_flushes_once() {
    use MoveAction::*;
    let state = Cell::default();
    let send = |message, origin| MoveLoop::handle(&state, message, LPARAM(origin), true);
    assert_eq!(send(WM_MOVE, 1), Pass);
    assert_eq!(send(WM_ENTERSIZEMOVE, 0), Pass);
    assert_eq!(send(WM_SIZING, 0), Pass);
    assert_eq!(send(WM_MOVE, 2), Pass);
    assert_eq!(send(WM_EXITSIZEMOVE, 0), Pass);
    send(WM_ENTERSIZEMOVE, 0);
    send(WM_MOVING, 0);
    assert_eq!(send(WM_MOVE, 3), Defer);
    assert_eq!(MoveLoop::handle(&state, WM_MOVE, LPARAM(4), false), Pass);
    assert_eq!(send(WM_EXITSIZEMOVE, 0), Pass);
    for end in [WM_EXITSIZEMOVE, WM_CANCELMODE, WM_SIZE, WM_DPICHANGED, WM_SHOWWINDOW, WM_CLOSE] {
        assert_eq!(send(WM_ENTERSIZEMOVE, 0), Pass);
        for x in [3, 4, -5] {
            assert_eq!(send(WM_MOVING, 0), Pass);
            assert_eq!(send(WM_MOVE, x), Defer);
        }
        assert_eq!(send(end, 0), Flush(LPARAM(-5)));
        assert_eq!(send(WM_EXITSIZEMOVE, 0), Pass);
        assert_eq!(send(WM_MOVE, 6), Pass);
    }
}
