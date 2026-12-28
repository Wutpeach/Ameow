use super::*;
use std::time::Instant;

pub(super) use crate::wheel_motion::WheelMotion;

impl NotesWindow {
    pub(super) fn intercept_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(lines) = crate::wheel_motion::discrete_lines(event) else {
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
        {
            self.wheel_motion = None;
            return;
        }
        let current = self.scroll.offset().y;
        let delta = px(self.reading.line_height().round() * lines);
        let previous_target = self
            .wheel_motion
            .as_ref()
            .filter(|m| m.continues(current, delta))
            .map(WheelMotion::target);
        self.wheel_motion = WheelMotion::retarget(
            self.wheel_motion.take(),
            current,
            self.scroll.max_offset().y,
            delta,
            Instant::now(),
        );
        if self.wheel_motion.as_ref().map(WheelMotion::target) != previous_target
            && self.wheel_motion.is_some()
        {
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
        {
            return;
        }
        let Some(frame) = motion.advance(current.y, self.scroll.max_offset().y, Instant::now())
        else {
            return;
        };
        self.scroll.set_offset(point(current.x, frame.offset));
        if frame.moving {
            self.wheel_motion = Some(motion);
            window.request_animation_frame();
        }
    }
}
