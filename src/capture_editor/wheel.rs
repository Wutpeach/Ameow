use super::*;

const IDLE: Duration = Duration::from_millis(380);
#[derive(Default)]
pub(super) struct Wheel {
    target: Option<(Option<u64>, Tool)>,
    last: Option<Instant>,
    remainder: f32,
    pub(super) changed: bool,
    pub(super) opacity: bool,
    before: Option<Rect>,
    pub(super) dirty: bool,
    pub(super) patch: Option<(ImagePoint, Arc<RenderImage>)>,
    timer: Option<Task<()>>,
}
impl Wheel {
    fn step(&mut self, delta: ScrollDelta) -> f32 {
        let (x, y) = match delta {
            ScrollDelta::Lines(p) => (p.x, p.y),
            ScrollDelta::Pixels(p) => (p.x.as_f32() / 36., p.y.as_f32() / 36.),
        };
        if y.abs() <= x.abs() || !y.is_finite() {
            return 0.;
        }
        if self.remainder * y < 0. {
            self.remainder = 0.;
        }
        self.remainder += y.clamp(-1., 1.);
        let ticks = self.remainder.trunc();
        self.remainder -= ticks;
        ticks
    }
}
impl CaptureEditor {
    pub(super) fn finish_wheel(&mut self, cx: &mut Context<Self>) {
        if self.wheel.target.is_none() {
            return;
        }
        let patch = self.wheel.patch.take();
        let old = std::mem::replace(
            &mut self.wheel,
            Wheel {
                patch,
                ..Default::default()
            },
        );
        if old.changed {
            self.remember_properties();
            self.image_dirty |= old.before.is_some();
            cx.notify();
        }
    }
    pub(super) fn wheel_adjust(&mut self, e: &ScrollEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.closed
            || self.pin.is_some()
            || !self.selected_area
            || self.selection_complete.is_some()
            || !self.has_controls()
            || self.drag.is_some()
            || self.scrub.is_some()
            || self.text_target.is_some()
            || self.input.read(cx).focus_handle(cx).is_focused(w)
            || self.menu.is_some()
            || self.help_open
            || self.compact.popup.is_some()
            || (if cfg!(target_os = "macos") {
                e.modifiers.control
            } else {
                e.modifiers.platform
            })
            || e.modifiers.alt
            || e.modifiers.shift
        {
            return;
        }
        let Some(tool) = self.current_tool() else {
            return;
        };
        let opacity = e.modifiers.control || e.modifiers.platform;
        if opacity && !matches!(self.group(), Group::Arrow | Group::Region | Group::Pen)
            || !opacity && tool == Tool::RegionFill
        {
            return;
        }
        let target = Some((self.selected, tool));
        if self.wheel.target != target
            || self.wheel.opacity != opacity
            || self.wheel.last.is_some_and(|t| t.elapsed() >= IDLE)
        {
            self.finish_wheel(cx);
        }
        self.wheel.target = target;
        self.wheel.opacity = opacity;
        self.wheel.last = Some(Instant::now());
        self.wheel.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE).await;
            let _ = this.update(cx, |v, cx| v.finish_wheel(cx));
        }));
        cx.stop_propagation();
        let step = self.wheel.step(e.delta);
        if step == 0. {
            return;
        }
        let g = self.group();
        let field = if opacity {
            properties::Field::Opacity
        } else {
            properties::Field::Primary
        };
        let (min, max) = self.field_limits(g, field);
        let value = self.field_value(g, field);
        let next = (value + step * if opacity { 5. } else { 1. }).clamp(min, max);
        if next == value {
            return;
        }
        if !self.wheel.changed
            && let Some(id) = self.selected
        {
            let Some(a) = self.doc.objects.iter().find(|a| a.id == id) else {
                return;
            };
            match a.style_bounds() {
                Ok(r) => self.wheel.before = Some(r),
                Err(e) => {
                    self.message = Some(e);
                    cx.notify();
                    return;
                }
            }
            self.doc.checkpoint();
        }
        self.wheel.changed = true;
        self.compact.clear_hover();
        self.double_click_selection = None;
        self.adjust(g, field, next, false, w, cx);
        if self.selected.is_some() {
            self.edit_changed(w, cx);
        }
    }
    pub(super) fn refresh_wheel_patch(&mut self, w: &mut Window) {
        if !self.wheel.dirty && !self.image_dirty {
            return;
        }
        self.wheel.dirty = false;
        if let Some((_, old)) = self.wheel.patch.take() {
            let _ = w.drop_image(old);
        }
        if self.image_dirty {
            if self.wheel.changed
                && let Some(a) = self
                    .doc
                    .objects
                    .iter()
                    .find(|a| Some(a.id) == self.selected)
            {
                self.wheel.before = a.style_bounds().ok().or(self.wheel.before);
            }
            return;
        }
        let (Some(id), Some(before)) = (self.selected, self.wheel.before) else {
            return;
        };
        let patch = self.pointer_for_output().and_then(|stamp| {
            self.doc.style_patch(id, before, |image, origin| {
                if let Some(stamp) = stamp {
                    stamp.paint(
                        image,
                        PixelRect {
                            x: self.desktop.x + origin.x as i32,
                            y: self.desktop.y + origin.y as i32,
                            width: image.width,
                            height: image.height,
                        },
                    );
                }
            })
        });
        match patch {
            Ok(Some((at, image))) => self.wheel.patch = Some((at, render_image(image))),
            Ok(None) => {}
            Err(_) => self.image_dirty = true,
        }
    }
}
