use super::*;
use std::time::Instant;

const WHEEL_SETTLE_MS: f32 = 145.;

pub(super) struct WheelMotion {
    from: Pixels,
    target: Pixels,
    last: Pixels,
    direction: f32,
    started: Instant,
}

impl NotesWindow {
    pub(super) fn intercept_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let ScrollDelta::Lines(lines) = event.delta else {
            self.wheel_motion = None;
            return;
        };
        if self.reduced
            || self.selecting
            || self.panel != Panel::Editor
            || self.slash.is_some()
            || self.current.editor.composing()
            || self.current.editor.is_locked()
            || self.pending_switch.is_some()
            || event.source != ScrollSource::Pointer
            || lines.x != 0.
            || !lines.y.is_finite()
            || lines.y == 0.
            || lines.y.fract() != 0.
        {
            // Fine wheel deltas and platform pixel/inertia keep GPUI's direct path.
            self.wheel_motion = None;
            return;
        }
        let current = self.scroll.offset().y;
        let direction = lines.y.signum();
        let previous = self
            .wheel_motion
            .take()
            .filter(|m| m.last == current && m.direction == direction);
        let from = previous.as_ref().map_or(current, |m| m.target);
        let target = (from + px(self.reading.line_height().round() * lines.y))
            .clamp(-self.scroll.max_offset().y, px(0.));
        if let Some(motion) = previous.filter(|m| m.target == target) {
            self.wheel_motion = Some(motion);
        } else if current != target {
            self.wheel_motion = Some(WheelMotion {
                from: current,
                target,
                last: current,
                direction,
                started: Instant::now(),
            });
            self.schedule_save(cx);
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(super) fn advance_wheel(&mut self, window: &Window) {
        let Some(mut motion) = self.wheel_motion.take() else {
            return;
        };
        let current = self.scroll.offset();
        if self.reduced
            || !self.visible
            || self.panel != Panel::Editor
            || self.slash.is_some()
            || self.current.editor.composing()
            || self.current.editor.is_locked()
            || current.y != motion.last
        {
            return;
        }
        let t = (motion.started.elapsed().as_secs_f32() * 1000. / WHEEL_SETTLE_MS).clamp(0.04, 1.);
        let target = motion.target.clamp(-self.scroll.max_offset().y, px(0.));
        let eased = 1. - (1. - t).powi(3);
        motion.last = if t == 1. {
            target
        } else {
            (motion.from + (target - motion.from) * eased)
                .clamp(-self.scroll.max_offset().y, px(0.))
        };
        self.scroll.set_offset(point(current.x, motion.last));
        if t < 1. && motion.last != target {
            self.wheel_motion = Some(motion);
            window.request_animation_frame();
        }
    }
}
