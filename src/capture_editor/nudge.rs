use super::*;

type Pixel = (i32, i32);

#[derive(Default)]
pub(super) enum Cursor {
    #[default]
    Disabled,
    Native(Vec<DisplayMapping>),
    #[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
    Simulated {
        at: Pixel,
        foreground: bool,
    },
}

fn advance(at: Pixel, delta: Pixel, steps: i32, valid: impl Fn(Pixel) -> bool) -> Pixel {
    let mut next = at;
    for _ in 0..steps {
        let proposed = (
            next.0.saturating_add(delta.0),
            next.1.saturating_add(delta.1),
        );
        if !valid(proposed) {
            break;
        }
        next = proposed;
    }
    next
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetCursorPos};
    pub(super) fn current(w: &Window, _: &[DisplayMapping]) -> Option<Pixel> {
        let hwnd = native::hwnd(w).ok()?;
        if !w.is_window_active() || !w.is_visible() || unsafe { GetForegroundWindow() } != hwnd {
            return None;
        }
        native::cursor_position().ok()
    }
    pub(super) fn warp(
        w: &Window,
        displays: &[DisplayMapping],
        from: Pixel,
        to: Pixel,
    ) -> Option<Pixel> {
        if current(w, displays) != Some(from) {
            return None;
        }
        unsafe { SetCursorPos(to.0, to.1) }.ok()?;
        current(w, displays)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> *const c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: *const c_void);
    }
    pub(super) fn current(w: &Window, displays: &[DisplayMapping]) -> Option<Pixel> {
        if !w.is_window_active() || !w.is_visible() {
            return None;
        }
        let event = unsafe { CGEventCreate(std::ptr::null()) };
        if event.is_null() {
            return None;
        }
        let at = unsafe { CGEventGetLocation(event) };
        unsafe { CFRelease(event) };
        displays
            .iter()
            .find_map(|d| d.logical_to_physical(at.x, at.y))
    }
    pub(super) fn warp(
        w: &Window,
        displays: &[DisplayMapping],
        from: Pixel,
        to: Pixel,
    ) -> Option<Pixel> {
        let (x, y) = displays
            .iter()
            .find_map(|d| d.physical_to_logical(to.0, to.1))?;
        if current(w, displays) != Some(from)
            || unsafe { CGWarpMouseCursorPosition(CGPoint { x, y }) } != 0
        {
            return None;
        }
        current(w, displays)
    }
}

impl CaptureEditor {
    pub(super) fn nudge_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = event.keystroke.modifiers;
        if self.closed
            || self.pin.is_some()
            || !self.has_controls()
            || self.text_target.is_some()
            || self.parameters.is_some()
            || self.compact.popup.is_some()
            || self.menu.is_some()
            || self.help_open
            || mods.control
            || mods.platform
            || mods.alt
        {
            return false;
        }
        let dragging = matches!(
            self.drag,
            Some(
                Drag::Select { .. }
                    | Drag::Resize { .. }
                    | Drag::ResizeFromOutside { .. }
                    | Drag::MoveSelection { .. }
            )
        );
        if !dragging && (self.selected_area || self.drag.is_some()) {
            return false;
        }
        let delta = match event.keystroke.key.as_str() {
            "a" | "A" | "left" => (-1, 0),
            "d" | "D" | "right" => (1, 0),
            "w" | "W" | "up" => (0, -1),
            "s" | "S" | "down" => (0, 1),
            _ => return false,
        };
        let step = if mods.shift { 10 } else { 1 };
        let desktop = self.desktop;
        let current_view = selection::pixel_bounds(
            self.view_rect,
            [desktop.width, desktop.height],
            [desktop.x, desktop.y],
        );
        // Only a captured drag may cross the active monitor onto a passive overlay.
        #[cfg(windows)]
        let cross = self.monitor_selection && matches!(self.drag, Some(Drag::Select { .. }));
        #[cfg(not(windows))]
        let cross = false;
        let valid =
            |(x, y): Pixel| desktop.contains(x, y) && (cross || current_view.contains(x, y));
        let actual = match &mut self.cursor {
            Cursor::Disabled => return true,
            Cursor::Native(displays) => {
                if !self.focus.is_focused(w) {
                    return true;
                }
                let Some(from) = platform::current(w, displays).filter(|&p| valid(p)) else {
                    return true;
                };
                let target = advance(from, delta, step, |p| {
                    valid(p) && displays.iter().any(|m| m.physical.contains(p.0, p.1))
                });
                if target == from {
                    return true;
                }
                let Some(at) = platform::warp(w, displays, from, target).filter(|&p| valid(p))
                else {
                    return true;
                };
                at
            }
            #[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
            Cursor::Simulated { at, foreground } => {
                if !*foreground || !valid(*at) {
                    return true;
                }
                *at = advance(*at, delta, step, valid);
                *at
            }
        };
        let source = [(actual.0 - desktop.x) as f32, (actual.1 - desktop.y) as f32];
        let (scale, origin, view) = self.transform(w);
        let mut local = [
            origin[0] + (source[0] - view.x) * scale,
            origin[1] + (source[1] - view.y) * scale,
        ];
        #[cfg(windows)]
        if self.monitor_selection {
            local = [
                (source[0] - view.x) / w.scale_factor(),
                (source[1] - view.y) / w.scale_factor(),
            ];
        }
        self.nudged = dragging;
        self.pointer_move(
            &MouseMoveEvent {
                position: point(px(local[0]), px(local[1])),
                pressed_button: dragging.then_some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        self.candidate_motion = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{PixelRect, advance};
    #[test]
    fn accelerated_steps_stop_at_display_gaps_and_cross_adjacent_negative_origins() {
        let a = PixelRect {
            x: -2560,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let b = PixelRect {
            x: 0,
            y: 200,
            width: 1920,
            height: 1080,
        };
        let valid = |(x, y)| a.contains(x, y) || b.contains(x, y);
        assert_eq!(advance((-4, 200), (1, 0), 10, valid), (6, 200));
        assert_eq!(advance((-4, 199), (1, 0), 10, valid), (-1, 199));
        assert_eq!(advance((1, 200), (-1, 0), 10, valid), (-9, 200));
    }
}
