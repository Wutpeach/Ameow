use super::*;

// Schema 1 used to record an editor window with a 38px header and a separate fit multiplier.
fn image_rect(saved: PinPlacement, r: Rect) -> Bounds<Pixels> {
    let [x, y, width, height] = saved.bounds;
    if saved.image_only {
        return Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
    }
    let available = (height - 38.).max(1.);
    let scale = (width / r.width).min(available / r.height) * saved.zoom;
    let (iw, ih) = (r.width * scale, r.height * scale);
    Bounds::new(
        point(
            px(x + (width - iw) / 2.),
            px(y + 38. + (available - ih) / 2.),
        ),
        size(px(iw), px(ih)),
    )
}

fn inside(mut bounds: Bounds<Pixels>, work: Bounds<Pixels>) -> Bounds<Pixels> {
    let fit = (work.size.width / bounds.size.width)
        .min(work.size.height / bounds.size.height)
        .min(1.);
    bounds.size.width = (bounds.size.width * fit).max(px(1.));
    bounds.size.height = (bounds.size.height * fit).max(px(1.));
    bounds.origin.x = bounds.origin.x.clamp(
        work.left(),
        (work.right() - bounds.size.width).max(work.left()),
    );
    bounds.origin.y = bounds.origin.y.clamp(
        work.top(),
        (work.bottom() - bounds.size.height).max(work.top()),
    );
    bounds
}

pub(super) fn recover(saved: PinPlacement, r: Rect, cx: &App) -> Bounds<Pixels> {
    let bounds = image_rect(saved, r);
    let displays = cx.displays();
    let display = displays
        .iter()
        .find(|d| {
            saved
                .display
                .is_some_and(|id| d.uuid().ok().map(|u| *u.as_bytes()) == Some(id))
        })
        .or_else(|| {
            displays
                .iter()
                .find(|d| d.bounds().contains(&bounds.origin))
        })
        .or_else(|| displays.iter().find(|d| d.bounds().intersects(&bounds)))
        .or(displays.first());
    display.map_or(bounds, |d| inside(bounds, d.visible_bounds()))
}

// Use the long edge so rounding the short edge never stalls a tiny image.
fn wheel_scale(source: Rect, size: Size<Pixels>, dpi: f32, step: f32) -> f32 {
    let length = source.width.max(source.height);
    let pixels = (size.width.max(size.height).as_f32() * dpi).round();
    let desired = (pixels * 1.1_f32.powf(step)).round();
    let next = if desired == pixels {
        pixels + step.signum()
    } else {
        desired
    };
    (next / length).clamp((pixels / length).min(0.05), 16.) / dpi
}

fn scale_bounds(image: Bounds<Pixels>, at: Point<Pixels>, next: Size<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(
            image.origin.x + at.x * (1. - next.width / image.size.width),
            image.origin.y + at.y * (1. - next.height / image.size.height),
        ),
        next,
    )
}

// The last GPUI mouse event can be stale after leaving or moving a pin.
fn pin_pointer(w: &Window) -> Point<Pixels> {
    if !w.is_visible() {
        return w.mouse_position();
    }
    #[cfg(windows)]
    if let Ok((x, y)) = native::cursor_position() {
        let scale = w.scale_factor();
        return point(px(x as f32 / scale), px(y as f32 / scale)) - native::pin_bounds(w).origin;
    }
    #[cfg(target_os = "macos")]
    if let Some(native) = crate::native::handle(w).window() {
        let at = native.mouseLocationOutsideOfEventStream();
        return point(px(at.x as f32), w.viewport_size().height - px(at.y as f32));
    }
    point(w.viewport_size().width / 2., w.viewport_size().height / 2.)
}

impl CaptureEditor {
    pub(super) fn plain_pin(&self) -> bool {
        self.pin.is_some() && self.pin_return.is_none()
    }
    pub(super) fn pin_image_bounds(&self, w: &Window) -> Bounds<Pixels> {
        #[cfg(test)]
        {
            self.pin_return
                .or(self.viewer.pending)
                .unwrap_or_else(|| w.bounds())
        }
        #[cfg(not(test))]
        {
            self.pin_return
                .or(self.viewer.pending)
                .unwrap_or_else(|| native::pin_bounds(w))
        }
    }
    pub(super) fn pin_footer(&self, width: f32) -> f32 {
        if self.pin_return.is_some() {
            toolbar_size(
                (width - 16.).max(1.),
                Some(56.),
                true,
                self.selected.is_some(),
            )[1] + 16.
        } else {
            0.
        }
    }
    fn edit_bounds(&self, image: Bounds<Pixels>, w: &Window, cx: &App) -> Bounds<Pixels> {
        let work = w.display(cx).map(|d| d.visible_bounds());
        let width = image
            .size
            .width
            .max(px(554.))
            .min(work.map_or(px(f32::MAX), |r| r.size.width));
        let height = (image.size.height.max(px(210.)) + px(self.pin_footer(width.as_f32())))
            .min(work.map_or(px(f32::MAX), |r| r.size.height));
        let bounds = Bounds::new(image.origin, size(width, height));
        if w.is_visible()
            && let Some(work) = work
        {
            inside(bounds, work)
        } else {
            bounds
        }
    }
    pub(super) fn resize_pin(
        &mut self,
        bounds: Bounds<Pixels>,
        promote: bool,
        cx: &mut Context<Self>,
    ) {
        self.position_pin(bounds, promote, None, cx);
    }
    pub(super) fn position_pin(
        &mut self,
        bounds: Bounds<Pixels>,
        promote: bool,
        restore: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.viewer.pending = Some(bounds);
        let handle = self.handle;
        // Position outside the App borrow: a monitor change can synchronously
        // notify GPUI. Never activate a restored window or show a fixture.
        cx.spawn(async move |view, cx| {
            let Some(view) = view.upgrade() else { return };
            let Ok(Some((frame, placement))) = handle.update(cx, |_, w, cx| {
                let editor = view.read(cx);
                if editor.closed
                    || editor.pin.is_none()
                    || (!promote && editor.viewer.pending != Some(bounds))
                {
                    return None;
                }
                let frame = if promote {
                    native::promote_pin(w)
                } else {
                    Ok(())
                };
                #[cfg(windows)]
                let placement = native::hwnd(w).map(|hwnd| {
                    let switching = editor.viewer.switching.is_some();
                    let target = switching.then(|| {
                        bounds
                            .size
                            .map(|v| (v.as_f32() * w.scale_factor()).round().max(1.) as u32)
                    });
                    native::prepare_thumbnail(hwnd, editor.pin_thumbnail(), target);
                    (hwnd, w.scale_factor())
                });
                #[cfg(not(windows))]
                let placement = native::place(w, bounds, cx);
                Some((frame, placement))
            }) else {
                return;
            };
            #[cfg(windows)]
            let placement = placement.and_then(|(hwnd, scale)| {
                let result = native::place_client(hwnd, bounds, scale);
                if restore == Some(true) {
                    use windows::Win32::UI::WindowsAndMessaging::*;
                    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                }
                result
            });
            #[cfg(windows)]
            let mut repaint = None;
            let _ = handle.update(cx, |_, w, cx| {
                w.bounds_changed(cx);
                view.update(cx, |v, cx| {
                    if v.viewer.pending == Some(bounds) {
                        v.viewer.pending = None;
                        #[cfg(windows)]
                        if v.viewer.switching.is_some() && placement.is_ok() {
                            repaint = native::hwnd(w).ok();
                        }
                        v.viewer.switching = None;
                        v.viewer.sync_light(w);
                    }
                    if let Err(e) = frame.and(placement) {
                        v.message = Some(e);
                    }
                    if restore.is_some() && v.edit_revision == 0 {
                        // Migrated geometry alone doesn't rewrite an old record.
                        v.pin_saved = Some((0, v.placement(w, cx)));
                    }
                    if v.plain_pin() {
                        v.schedule_pin(w, cx);
                    }
                    cx.notify();
                });
            });
            // WM_SIZE replaced the swap chain. Submit the new scene in this
            // same turn, once bounds and state agree and GPUI is unborrowed.
            #[cfg(windows)]
            if let Some(hwnd) = repaint {
                use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_PAINT};
                unsafe {
                    SendMessageW(hwnd, WM_PAINT, None, None);
                }
            }
            #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
            let _ = handle.update(cx, |_, w, _| fixture::pin_transition::placed(w));
        })
        .detach();
    }
    pub(super) fn pin_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pin.is_none() {
            return;
        }
        self.finish_parameter_drag(w, cx);
        self.cancel_drag(w, cx);
        self.commit_text(w, cx);
        self.tool = None;
        self.selected = None;
        self.parameters = None;
        self.compact = Default::default();
        let bounds = if let Some(image) = self.pin_return.take() {
            image
        } else {
            let image = self.full_pin_bounds(w, cx);
            self.viewer.cancel();
            self.viewer.lens = None;
            self.pin_return = Some(image);
            self.edit_bounds(image, w, cx)
        };
        self.resize_pin(bounds, false, cx);
        w.focus(&self.focus, cx);
        cx.notify();
    }
    pub(super) fn zoom_pin(
        &mut self,
        scroll: Option<&ScrollEvent>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.pin.is_none()
            || self.viewer.busy()
            || self.drag.is_some()
            || self.scrub.is_some()
            || self.pin_menu.is_some()
            || self.text_target.is_some()
            || self.parameters.is_some()
        {
            return;
        }
        let b = self.pin_image_bounds(w);
        let mut r = self.doc.selection;
        if let Some(lens) = self.viewer.lens
            && scroll.is_some()
        {
            let image = lens.image(b.size);
            r.width *= b.size.width / image.size.width;
            r.height *= b.size.height / image.size.height;
        }
        let dpi = w.scale_factor();
        let (scale, at) = if let Some(e) = scroll {
            let y = e.delta.pixel_delta(px(24.)).y.as_f32();
            if !y.is_finite() || y == 0. {
                return;
            }
            let step = match e.delta {
                ScrollDelta::Lines(_) => y.signum(),
                ScrollDelta::Pixels(_) => (y / 36.).clamp(-1., 1.),
            };
            let at = if self.pin_return.is_some() {
                point(b.size.width / 2., b.size.height / 2.)
            } else {
                e.position
            };
            // A burst can arrive before the HWND reaches the pending bounds.
            // Keep the screen anchor fixed across those client origins.
            #[cfg(windows)]
            let at = if self.plain_pin() && self.viewer.pending.is_some() {
                at + (native::pin_bounds(w).origin - b.origin)
            } else {
                at
            };
            (wheel_scale(r, b.size, dpi, step), at)
        } else {
            (1. / dpi, point(b.size.width / 2., b.size.height / 2.))
        };
        let next = size(
            px((r.width * scale * dpi).round().max(1.) / dpi),
            px((r.height * scale * dpi).round().max(1.) / dpi),
        );
        let bounds = scale_bounds(b, at, next);
        let mut target = bounds;
        if let Some(d) = w.display(cx) {
            let work = d.visible_bounds();
            // A reset restores source pixels even for a multi-monitor crop.
            // A large pin can always shrink gradually toward the work area.
            let limit = Bounds::new(
                work.origin,
                size(
                    work.size.width.max(b.size.width),
                    work.size.height.max(b.size.height),
                ),
            );
            if scroll.is_some() {
                target.size = inside(bounds, limit).size;
            }
            if w.is_visible() {
                let area = Bounds::new(
                    work.origin,
                    size(
                        work.size.width.max(target.size.width),
                        work.size.height.max(target.size.height),
                    ),
                );
                target = inside(target, area);
            }
        }
        // As for R, prepare the shadow before WM_SIZE and paint the resized
        // image in the same turn, once GPUI has the matching viewport.
        #[cfg(windows)]
        if scroll.is_some() && self.plain_pin() && target.size != b.size {
            self.viewer.begin_switch(w, self.viewer.lens);
        }
        if let Some(lens) = self.viewer.lens {
            if scroll.is_some() {
                if target.size != b.size {
                    let mut lens = lens.at_dpi(dpi);
                    lens.reanchor(self.full_pin_bounds(w, cx), target);
                    self.viewer.lens = Some(lens);
                    self.resize_pin(target, false, cx);
                }
                return;
            }
            self.viewer.lens = None;
        } else if target.size == b.size {
            return;
        }
        self.zoom = (target.size.width.as_f32() * dpi / r.width).clamp(0.05, 16.);
        let window = if self.pin_return.is_some() {
            self.pin_return = Some(target);
            self.schedule_pin(w, cx);
            self.edit_bounds(target, w, cx)
        } else {
            target
        };
        self.resize_pin(window, false, cx);
    }
    pub(super) fn pin_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pin.is_none() {
            return false;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if self.viewer.busy() {
            if key == "escape" {
                self.viewer.cancel();
                cx.notify();
            }
            return true;
        }
        if self.pin_menu.is_some() {
            if key == "escape" {
                self.dismiss_pin_menu(cx);
            }
            return true;
        }
        let primary = if cfg!(windows) { m.control } else { m.platform };
        let a = match (key, primary, m.shift) {
            ("r" | "R", false, false)
                if self.plain_pin() && !m.alt && !m.control && !m.platform =>
            {
                Action::PinToggle(pin_pointer(w))
            }
            ("space", false, false) if !m.alt && !m.control && !m.platform => Action::Tools,
            ("0", true, false) if !m.alt => Action::PinOriginal,
            ("w", true, false) if !m.alt => Action::Close,
            ("c", true, false) if !m.alt => Action::CopyKeep,
            ("s", true, false) if !m.alt => Action::Save,
            ("s", true, true) if !m.alt => Action::SaveAs,
            ("enter", false, false) if self.plain_pin() => Action::CopyKeep,
            _ => return self.plain_pin(),
        };
        if !e.is_held && self.drag.is_none() {
            self.action(a, w, cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{PinPlacement, Rect, image_rect, inside, scale_bounds, wheel_scale};
    use gpui::{Bounds, point, px, size};
    #[test]
    fn old_editor_applies_its_header_and_zoom_exactly_once() {
        let saved: PinPlacement =
            serde_json::from_str(r#"{"bounds":[-940,20,800,538],"zoom":0.75}"#).unwrap();
        let r = Rect {
            x: 0.,
            y: 0.,
            width: 800.,
            height: 400.,
        };
        let b = image_rect(saved, r);
        assert_eq!(
            b,
            Bounds::new(point(px(-840.), px(158.)), size(px(600.), px(300.)))
        );
        let next = PinPlacement {
            bounds: [-840., 158., 600., 300.],
            image_only: true,
            ..saved
        };
        assert_eq!(image_rect(next, r), b);
    }
    #[test]
    fn tiny_zoom_and_monitor_edges_preserve_the_image_anchor() {
        let r = Rect {
            x: 0.,
            y: 0.,
            width: 2.,
            height: 1.,
        };
        assert_eq!(wheel_scale(r, size(px(2.), px(1.)), 1., 1.), 1.5);
        assert_eq!(wheel_scale(r, size(px(2.), px(1.)), 1., -1.), 0.5);
        let b = Bounds::new(point(px(-100.), px(50.)), size(px(100.), px(50.)));
        let target = scale_bounds(b, point(px(25.), px(10.)), size(px(200.), px(100.)));
        assert_eq!(target.origin, point(px(-125.), px(40.)));
        let work = Bounds::new(point(px(-1000.), px(0.)), size(px(1000.), px(600.)));
        assert_eq!(inside(target, work).origin, point(px(-200.), px(40.)));
    }
}
