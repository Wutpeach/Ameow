use super::{pin_lens::Lens, *};

#[derive(Default)]
pub(super) struct Viewer {
    pub(super) lens: Option<Lens>,
    pub(super) pending: Option<Bounds<Pixels>>,
    pub(super) switching: Option<PreviousView>,
    gesture: Option<Gesture>,
    #[cfg(all(windows, not(test)))]
    pub(super) capture: Option<pin_capture::Capture>,
    #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fixture_shift: bool,
    lit: bool,
    #[cfg(all(target_os = "macos", not(test)))]
    light: native::PinLight,
}

pub(super) struct PreviousView {
    viewport: Size<Pixels>,
    lens: Option<Lens>,
}

#[derive(Clone, Copy)]
enum Gesture {
    Press(Point<Pixels>),
    Select {
        anchor: Point<Pixels>,
        end: Point<Pixels>,
    },
    Pan {
        start: Lens,
        at: Point<Pixels>,
    },
}

impl Viewer {
    pub(super) fn begin_switch(&mut self, w: &Window, previous: Option<Lens>) {
        self.switching.get_or_insert(PreviousView {
            viewport: w.viewport_size(),
            lens: previous,
        });
    }
    pub(super) fn sync_light(&mut self, w: &Window) {
        #[cfg(not(test))]
        let thumbnail = self
            .visible_lens(w.viewport_size())
            .is_some_and(|lens| lens.thumbnail);
        #[cfg(all(target_os = "macos", not(test)))]
        let result = self.light.sync(w, self.lit, thumbnail);
        #[cfg(all(windows, not(test)))]
        let result = native::set_pin_selected(w, self.lit, thumbnail);
        #[cfg(test)]
        let _ = w;
        #[cfg(not(test))]
        if let Err(error) = result {
            eprintln!("PIN light: {error}");
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.gesture.is_some()
    }
    fn capture_lost(&self) -> bool {
        #[cfg(all(windows, not(test)))]
        return self
            .capture
            .as_ref()
            .is_some_and(pin_capture::Capture::lost);
        #[cfg(not(all(windows, not(test))))]
        false
    }
    fn finish(&mut self) -> Option<Gesture> {
        #[cfg(all(windows, not(test)))]
        self.capture.take();
        self.gesture.take()
    }
    pub(super) fn cancel(&mut self) {
        if let Some(Gesture::Pan { start, .. }) = self.finish() {
            self.lens = Some(start);
        }
    }
    // Input already targets the requested view. Paint the previous view until
    // the platform delivers the matching resize, including intervening draws.
    fn visible_lens(&self, viewport: Size<Pixels>) -> Option<Lens> {
        if let Some(previous) = &self.switching
            && previous.viewport == viewport
        {
            return previous.lens;
        }
        self.lens
    }
    pub(super) fn image(&self, viewport: Size<Pixels>) -> Bounds<Pixels> {
        self.visible_lens(viewport).map_or_else(
            || Bounds::new(Point::default(), viewport),
            |lens| lens.image(viewport),
        )
    }
    fn update(&mut self, to: Point<Pixels>, viewport: Size<Pixels>) -> bool {
        let Some(gesture) = self.gesture else {
            return false;
        };
        self.gesture = Some(match gesture {
            Gesture::Press(anchor) | Gesture::Select { anchor, .. } => {
                let delta = to - anchor;
                if matches!(gesture, Gesture::Press(_))
                    && delta.x.as_f32().hypot(delta.y.as_f32()) < 4.
                {
                    return false;
                }
                Gesture::Select { anchor, end: to }
            }
            Gesture::Pan { start, at } => {
                let mut lens = start;
                lens.pan(to - at, viewport);
                self.lens = Some(lens);
                Gesture::Pan { start, at }
            }
        });
        true
    }
    pub(super) fn selection(&self, w: &Window) -> Option<AnyElement> {
        let Gesture::Select { anchor, end } = self.gesture? else {
            return None;
        };
        let size = w.viewport_size();
        let (_, region) = Lens::crop(
            Bounds::new(Point::default(), size),
            anchor,
            end,
            w.scale_factor(),
        )?;
        let mut overlay = div().absolute().top_0().left_0().size_full();
        let (x, y, r, b) = (region.left(), region.top(), region.right(), region.bottom());
        for (left, top, width, height) in [
            (px(0.), px(0.), size.width, y),
            (px(0.), b, size.width, size.height - b),
            (px(0.), y, x, b - y),
            (r, y, size.width - r, b - y),
        ] {
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(width)
                    .h(height)
                    .bg(rgba(0x10192772)),
            );
        }
        Some(
            overlay
                .child(
                    div()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(r - x)
                        .h(b - y)
                        .border_1()
                        .border_color(rgb(0x74a8e8)),
                )
                .into_any_element(),
        )
    }
}

impl CaptureEditor {
    pub(super) fn pin_reduced(&self) -> bool {
        self.viewer.lens.is_some()
    }
    pub(super) fn pin_light(&mut self, lit: bool, w: &Window) {
        if self.pin.is_none() || self.viewer.lit == lit {
            return;
        }
        self.viewer.lit = lit;
        self.viewer.sync_light(w);
    }
    pub(super) fn pin_thumbnail(&self) -> bool {
        self.viewer.lens.is_some_and(|lens| lens.thumbnail)
    }
    pub(super) fn pin_focus_lost(&mut self, w: &Window) {
        self.viewer.cancel();
        if self.pin_menu.is_none() {
            self.pin_light(false, w);
        }
    }
    pub(super) fn pin_menu_ended(&mut self, cx: &mut Context<Self>) {
        if self.closed || !self.viewer.lit {
            return;
        }
        let handle = self.handle;
        // Native focus returns after the owned popup is destroyed.
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(75))
                .await;
            let _ = handle.update(cx, |_, w, cx| {
                if !w.is_window_active() {
                    let _ = view.update(cx, |v, _| {
                        if !v.closed {
                            v.pin_focus_lost(w);
                        }
                    });
                }
            });
        })
        .detach();
    }
    pub(super) fn full_pin_bounds(&self, w: &Window, cx: &App) -> Bounds<Pixels> {
        let current = self.pin_image_bounds(w);
        let Some(lens) = self.viewer.lens else {
            return current;
        };
        let work = if w.is_visible() {
            w.display(cx).map(|d| d.visible_bounds())
        } else {
            None
        };
        lens.at_dpi(w.scale_factor()).restore(current, work)
    }
    pub(super) fn toggle_pin(&mut self, at: Point<Pixels>, w: &Window, cx: &mut Context<Self>) {
        if !self.plain_pin() || self.viewer.busy() {
            return;
        }
        let full = self.full_pin_bounds(w, cx);
        let previous = self.viewer.lens;
        let next = if self.viewer.lens.take().is_some() {
            full
        } else {
            let (lens, small) = Lens::square(full, at, w.scale_factor());
            if small == full {
                return;
            }
            self.viewer.lens = Some(lens);
            small
        };
        self.viewer.begin_switch(w, previous);
        self.resize_pin(next, false, cx);
    }
    pub(super) fn pin_press(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.focus, cx);
        if self.viewer.capture_lost() {
            self.viewer.cancel();
        }
        if self.viewer.busy() {
            self.viewer.cancel();
            cx.notify();
            return;
        }
        let shift = e.modifiers.shift;
        #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
        let shift = shift || (!w.is_visible() && self.viewer.fixture_shift);
        if e.button == MouseButton::Right {
            self.viewer.gesture = Some(Gesture::Press(e.position));
        } else if shift && let Some(start) = self.viewer.lens.filter(|lens| !lens.thumbnail) {
            #[cfg(all(windows, not(test)))]
            {
                self.viewer.capture = pin_capture::Capture::observe(w, cx);
            }
            self.viewer.gesture = Some(Gesture::Pan {
                start,
                at: e.position,
            });
        } else if w.is_visible()
            && let Err(error) = native::start_pin_move(w)
        {
            self.message = Some(error);
            cx.notify();
        }
    }
    // The image's on_mouse_move is limited to hovered pixels. Subscribe
    // before the first down so even a single fast move can leave the window.
    pub(super) fn track_pin_pan(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |_, _, w, _| {
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase == DispatchPhase::Capture
                        && let Some(view) = view.upgrade()
                        && matches!(view.read(cx).viewer.gesture, Some(Gesture::Pan { .. }))
                    {
                        view.update(cx, |v, cx| v.pin_motion(e, w, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }
    pub(super) fn pin_motion(&mut self, e: &MouseMoveEvent, w: &Window, cx: &mut Context<Self>) {
        let expected = match self.viewer.gesture {
            None => return,
            Some(Gesture::Pan { .. }) => MouseButton::Left,
            _ => MouseButton::Right,
        };
        if self.viewer.capture_lost() || e.pressed_button != Some(expected) {
            self.viewer.cancel();
            cx.notify();
        } else if self.viewer.update(e.position, w.viewport_size()) {
            cx.notify();
        }
    }
    pub(super) fn pin_release(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.plain_pin() || !self.viewer.busy() {
            return;
        }
        if matches!(self.viewer.gesture, Some(Gesture::Pan { .. }))
            != (e.button == MouseButton::Left)
        {
            return;
        }
        if self.viewer.capture_lost() {
            self.viewer.cancel();
            cx.notify();
            return;
        }
        self.viewer.update(e.position, w.viewport_size());
        match self.viewer.finish() {
            Some(Gesture::Press(at)) => self.open_pin_menu(at, w, cx),
            Some(Gesture::Select { anchor, end }) => {
                let b = self.pin_image_bounds(w);
                let next = match self.viewer.lens {
                    Some(lens) => lens.at_dpi(w.scale_factor()).recrop(b, anchor, end),
                    None => Lens::crop(b, anchor, end, w.scale_factor()),
                };
                if let Some((lens, target)) = next {
                    self.viewer.lens = Some(lens);
                    self.resize_pin(target, false, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }
}
