use super::*;
use crate::wheel_motion::{Frame, WheelMotion, discrete_lines};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope(Page, bool, Option<maintenance::Overlay>);

#[derive(Default)]
pub(super) struct WheelState {
    scope: Option<Scope>,
    motion: Option<WheelMotion>,
}

impl WheelState {
    pub(super) fn clear(&mut self) {
        self.motion = None;
    }

    fn sync(&mut self, scope: Scope, active: bool) {
        if self.scope != Some(scope) || !active {
            self.clear();
        }
        self.scope = Some(scope);
    }

    fn frame(&mut self, current: Pixels, maximum: Pixels, now: Instant) -> Option<Frame> {
        let mut motion = self.motion.take()?;
        let frame = motion.advance(current, maximum, now)?;
        if frame.moving {
            self.motion = Some(motion);
        }
        Some(frame)
    }
}

enum Surface {
    Scroll(ScrollHandle),
    List(ListState),
}
impl Surface {
    fn offset(&self) -> Point<Pixels> {
        match self {
            Self::Scroll(scroll) => scroll.offset(),
            Self::List(list) => list.scroll_px_offset_for_scrollbar(),
        }
    }
    fn maximum(&self) -> Pixels {
        match self {
            Self::Scroll(scroll) => scroll.max_offset().y,
            Self::List(list) => list.max_offset_for_scrollbar().y,
        }
    }
    fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Scroll(scroll) => scroll.bounds(),
            Self::List(list) => list.viewport_bounds(),
        }
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        match self {
            Self::Scroll(scroll) => scroll.set_offset(offset),
            Self::List(list) => list.set_offset_from_scrollbar(offset),
        }
    }
}

impl SettingsWindow {
    fn scroll_scope(&self) -> Scope {
        Scope(self.page, self.notices_open, self.overlay)
    }

    fn scroll_surface(&self) -> Surface {
        if self.overlay.is_some() {
            Surface::Scroll(self.overlay_scroll.clone())
        } else if self.notices_open {
            Surface::List(self.notices_scroll.clone())
        } else {
            Surface::Scroll(self.scroll.clone())
        }
    }

    fn scroll_motion_allowed(&self) -> bool {
        !self.closed_for_reuse
            && !self.projection.reduced
            && !self.selects.iter().any(|select| select.open)
            && !self.browser_ui.has_selected()
            && (!self.notices_open || !self.notices_scroll.is_scrollbar_dragging())
    }

    pub(super) fn advance_settings_wheel(&mut self, window: &Window) {
        let scope = self.scroll_scope();
        let active = self.scroll_motion_allowed();
        self.wheel.sync(scope, active);
        if self.wheel.motion.is_none() {
            return;
        }
        let surface = self.scroll_surface();
        let offset = surface.offset();
        let Some(frame) = self
            .wheel
            .frame(offset.y, surface.maximum(), Instant::now())
        else {
            return;
        };
        surface.set_offset(point(offset.x, frame.offset));
        if frame.moving {
            window.request_animation_frame();
        }
    }

    fn intercept_settings_wheel(
        &mut self,
        event: &ScrollEvent,
        line_height: Pixels,
        cx: &mut Context<Self>,
    ) {
        let scope = self.scroll_scope();
        let active = self.scroll_motion_allowed();
        self.wheel.sync(scope, active);
        let surface = self.scroll_surface();
        if !surface.bounds().contains(&event.position) {
            return;
        }
        let Some(lines) = discrete_lines(event).filter(|_| active) else {
            self.wheel.clear();
            return;
        };
        self.update_interaction(cx);
        let dismissed = self.component_menu_open || self.help_open.is_some();
        self.component_menu_open = false;
        self.help_open = None;
        let current = surface.offset().y;
        let delta = line_height * lines;
        let previous_target = self
            .wheel
            .motion
            .as_ref()
            .filter(|m| m.continues(current, delta))
            .map(WheelMotion::target);
        self.wheel.motion = WheelMotion::retarget(
            self.wheel.motion.take(),
            current,
            surface.maximum(),
            delta,
            Instant::now(),
        );
        let changed = self.wheel.motion.as_ref().map(WheelMotion::target) != previous_target;
        if (changed && self.wheel.motion.is_some()) || dismissed {
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(super) fn settings_wheel_capture(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let line_height = window.line_height();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase.capture() && hitbox.should_handle_scroll(window) {
                        let _ = owner.update(cx, |this, cx| {
                            this.intercept_settings_wheel(event, line_height, cx)
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn wheel_snapshot(&self) -> serde_json::Value {
        let surface = self.scroll_surface();
        let bounds = surface.bounds();
        serde_json::json!({
            "offset_y": f32::from(surface.offset().y), "maximum_y": f32::from(surface.maximum()),
            "moving": self.wheel.motion.is_some(),
            "viewport": [f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width), f32::from(bounds.size.height)],
        })
    }

    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn fixture_wheel(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let y = command["y"].as_f64().ok_or("Missing wheel y")? as f32;
        let x = command["x"].as_f64().unwrap_or(0.) as f32;
        let surface = self.scroll_surface();
        let position = surface.bounds().center();
        let delta = if command["pixels"].as_bool().unwrap_or(false) {
            ScrollDelta::Pixels(point(px(x), px(y)))
        } else {
            ScrollDelta::Lines(point(x, y))
        };
        window.on_next_frame(move |window, cx| {
            window.dispatch_event(
                ScrollEvent {
                    position,
                    delta,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::time::Duration;

    fn moving(scope: Scope) -> WheelState {
        WheelState {
            scope: Some(scope),
            motion: WheelMotion::retarget(None, px(0.), px(500.), px(-60.), Instant::now()),
        }
    }

    #[test]
    fn page_notice_and_overlay_changes_cancel_the_old_destination() {
        let initial = Scope(Page::General, false, None);
        for next in [
            Scope(Page::Notes, false, None),
            Scope(Page::General, true, None),
            Scope(
                Page::General,
                false,
                Some(maintenance::Overlay::Diagnostics),
            ),
        ] {
            let mut wheel = moving(initial);
            wheel.sync(next, true);
            assert!(wheel.frame(px(0.), px(500.), Instant::now()).is_none());
        }
    }

    #[test]
    fn hidden_close_reduced_motion_and_input_cancellation_cannot_resume() {
        let scope = Scope(Page::General, false, None);
        let mut wheel = moving(scope);
        wheel.sync(scope, false);
        wheel.sync(scope, true);
        assert!(wheel.frame(px(0.), px(500.), Instant::now()).is_none());
        let mut wheel = moving(scope);
        wheel.clear();
        wheel.sync(scope, true);
        assert!(wheel.frame(px(0.), px(500.), Instant::now()).is_none());
    }

    #[test]
    fn same_page_refresh_keeps_the_original_destination() {
        let scope = Scope(Page::General, false, None);
        let now = Instant::now();
        let mut wheel = WheelState {
            scope: Some(scope),
            motion: WheelMotion::retarget(None, px(0.), px(500.), px(-60.), now),
        };
        wheel.sync(scope, true);
        let frame = wheel
            .frame(px(0.), px(500.), now + Duration::from_millis(145))
            .unwrap();
        assert_eq!(frame.offset, px(-60.));
        assert!(!frame.moving);
    }
}
