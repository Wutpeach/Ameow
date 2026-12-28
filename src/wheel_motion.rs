//! Discrete wheel motion shared by Notes and settings. Pixel input stays with GPUI.
use gpui::{Pixels, ScrollDelta, ScrollEvent, ScrollSource, px};
use std::time::Instant;

const SETTLE_MS: f32 = 145.;

pub(crate) fn discrete_lines(event: &ScrollEvent) -> Option<f32> {
    let ScrollDelta::Lines(lines) = event.delta else {
        return None;
    };
    (event.source == ScrollSource::Pointer
        && lines.x == 0.
        && lines.y.is_finite()
        && lines.y != 0.
        && lines.y.fract() == 0.)
        .then_some(lines.y)
}

pub(crate) struct WheelMotion {
    from: Pixels,
    target: Pixels,
    last: Pixels,
    direction: f32,
    started: Instant,
}

pub(crate) struct Frame {
    pub offset: Pixels,
    pub moving: bool,
}

impl WheelMotion {
    pub(crate) fn target(&self) -> Pixels {
        self.target
    }

    pub(crate) fn continues(&self, current: Pixels, delta: Pixels) -> bool {
        self.last == current && self.direction == f32::from(delta).signum()
    }

    pub(crate) fn retarget(
        previous: Option<Self>,
        current: Pixels,
        maximum: Pixels,
        delta: Pixels,
        now: Instant,
    ) -> Option<Self> {
        let direction = f32::from(delta).signum();
        let previous = previous.filter(|m| m.continues(current, delta));
        let from = previous.as_ref().map_or(current, |m| m.target);
        let target = (from + delta).clamp(-maximum, px(0.));
        if let Some(motion) = previous.filter(|m| m.target == target) {
            Some(motion)
        } else if current != target {
            Some(Self {
                from: current,
                target,
                last: current,
                direction,
                started: now,
            })
        } else {
            None
        }
    }

    pub(crate) fn advance(
        &mut self,
        current: Pixels,
        maximum: Pixels,
        now: Instant,
    ) -> Option<Frame> {
        if current != self.last {
            return None;
        }
        let t =
            (now.duration_since(self.started).as_secs_f32() * 1000. / SETTLE_MS).clamp(0.04, 1.);
        let target = self.target.clamp(-maximum, px(0.));
        let eased = 1. - (1. - t).powi(3);
        self.last = if t == 1. {
            target
        } else {
            (self.from + (target - self.from) * eased).clamp(-maximum, px(0.))
        };
        Some(Frame {
            offset: self.last,
            moving: t < 1. && self.last != target,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;
    use std::time::Duration;

    #[test]
    fn one_notch_moves_between_frames_then_stops_at_the_system_step() {
        let now = Instant::now();
        let mut motion = WheelMotion::retarget(None, px(0.), px(500.), px(-60.), now).unwrap();
        let first = motion.advance(px(0.), px(500.), now).unwrap();
        assert!(first.offset < px(0.) && first.offset > px(-60.) && first.moving);
        let middle = motion
            .advance(first.offset, px(500.), now + Duration::from_millis(70))
            .unwrap();
        assert!(middle.offset < first.offset && middle.offset > px(-60.) && middle.moving);
        let end = motion
            .advance(middle.offset, px(500.), now + Duration::from_millis(145))
            .unwrap();
        assert_eq!(end.offset, px(-60.));
        assert!(!end.moving);
    }

    #[test]
    fn repeated_notches_accumulate_and_reversal_starts_at_the_presented_position() {
        let now = Instant::now();
        let mut motion = WheelMotion::retarget(None, px(0.), px(500.), px(-60.), now).unwrap();
        let first = motion
            .advance(px(0.), px(500.), now + Duration::from_millis(40))
            .unwrap()
            .offset;
        let mut motion = WheelMotion::retarget(
            Some(motion),
            first,
            px(500.),
            px(-60.),
            now + Duration::from_millis(40),
        )
        .unwrap();
        let end = motion
            .advance(first, px(500.), now + Duration::from_millis(185))
            .unwrap();
        assert_eq!(end.offset, px(-120.));
        let mut motion = WheelMotion::retarget(None, px(-120.), px(500.), px(-60.), now).unwrap();
        let current = motion
            .advance(px(-120.), px(500.), now + Duration::from_millis(40))
            .unwrap()
            .offset;
        let mut reverse = WheelMotion::retarget(
            Some(motion),
            current,
            px(500.),
            px(60.),
            now + Duration::from_millis(40),
        )
        .unwrap();
        let first = reverse
            .advance(current, px(500.), now + Duration::from_millis(41))
            .unwrap();
        assert!(first.offset > current);
        let end = reverse
            .advance(first.offset, px(500.), now + Duration::from_millis(185))
            .unwrap();
        assert_eq!(end.offset, current + px(60.));
    }

    #[test]
    fn pushing_against_a_bound_does_not_restart_or_keep_requesting_frames() {
        let now = Instant::now();
        let mut motion = WheelMotion::retarget(None, px(0.), px(40.), px(-60.), now).unwrap();
        let first = motion
            .advance(px(0.), px(40.), now + Duration::from_millis(70))
            .unwrap()
            .offset;
        let mut motion = WheelMotion::retarget(
            Some(motion),
            first,
            px(40.),
            px(-60.),
            now + Duration::from_millis(70),
        )
        .unwrap();
        let end = motion
            .advance(first, px(40.), now + Duration::from_millis(145))
            .unwrap();
        assert_eq!(end.offset, px(-40.));
        assert!(!end.moving);
        assert!(WheelMotion::retarget(None, px(-40.), px(40.), px(-60.), now).is_none());
        assert!(WheelMotion::retarget(None, px(0.), px(40.), px(60.), now).is_none());
        assert!(WheelMotion::retarget(None, px(0.), px(0.), px(-60.), now).is_none());
    }

    #[test]
    fn layout_shrink_clamps_and_direct_scroll_takes_ownership() {
        let now = Instant::now();
        let mut motion = WheelMotion::retarget(None, px(0.), px(500.), px(-400.), now).unwrap();
        let end = motion
            .advance(px(0.), px(20.), now + Duration::from_millis(145))
            .unwrap();
        assert_eq!(end.offset, px(-20.));
        assert!(!end.moving);
        let mut motion = WheelMotion::retarget(None, px(0.), px(500.), px(-60.), now).unwrap();
        assert!(motion.advance(px(-10.), px(500.), now).is_none());
        let mut next =
            WheelMotion::retarget(Some(motion), px(-10.), px(500.), px(-60.), now).unwrap();
        assert_eq!(
            next.advance(px(-10.), px(500.), now + Duration::from_millis(145))
                .unwrap()
                .offset,
            px(-70.)
        );
    }

    #[test]
    fn unrelated_repaints_do_not_restart_the_clock() {
        let now = Instant::now();
        let mut motion = WheelMotion::retarget(None, px(0.), px(500.), px(-60.), now).unwrap();
        let mut offset = px(0.);
        for ms in [0, 12, 20, 20, 41, 70, 96, 144] {
            offset = motion
                .advance(offset, px(500.), now + Duration::from_millis(ms))
                .unwrap()
                .offset;
        }
        let end = motion
            .advance(offset, px(500.), now + Duration::from_millis(145))
            .unwrap();
        assert_eq!(end.offset, px(-60.));
        assert!(!end.moving);
    }

    #[test]
    fn precise_horizontal_and_synthetic_inputs_remain_direct() {
        let mut event = ScrollEvent {
            delta: ScrollDelta::Lines(point(0., -3.)),
            ..Default::default()
        };
        assert_eq!(discrete_lines(&event), Some(-3.));
        for lines in [
            point(0., -0.5),
            point(1., -3.),
            point(0., 0.),
            point(0., f32::NAN),
            point(0., f32::INFINITY),
        ] {
            event.delta = ScrollDelta::Lines(lines);
            assert_eq!(discrete_lines(&event), None);
        }
        event.delta = ScrollDelta::Pixels(point(px(0.), px(-60.)));
        assert_eq!(discrete_lines(&event), None);
        event.delta = ScrollDelta::Lines(point(0., -3.));
        event.source = ScrollSource::Touch;
        assert_eq!(discrete_lines(&event), None);
    }
}
