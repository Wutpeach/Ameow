use super::*;
use ameow_next::screen_capture::{self, DisplayMapping, PixelRect};

fn display_for(anchor: Option<CaptureRect>) -> Result<DisplayMapping, String> {
    let displays = screen_capture::displays()?;
    let mut best = displays.first().ok_or("Display unavailable")?;
    if let Some(r) = anchor {
        let area = PixelRect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        };
        if let Some((_, display)) = displays
            .iter()
            .filter_map(|d| {
                let part = area.intersection(d.physical)?;
                Some((u64::from(part.width) * u64::from(part.height), d))
            })
            .max_by_key(|p| p.0)
        {
            best = display;
        }
    }
    Ok(best.clone())
}

pub(super) fn logical_rect(r: CaptureRect, d: &DisplayMapping) -> Bounds<Pixels> {
    Bounds::new(
        point(
            px((d.logical.x + (r.x as f64 - d.physical.x as f64) / d.scale_x) as f32),
            px((d.logical.y + (r.y as f64 - d.physical.y as f64) / d.scale_y) as f32),
        ),
        size(
            px((r.width as f64 / d.scale_x) as f32),
            px((r.height as f64 / d.scale_y) as f32),
        ),
    )
}

pub(super) fn overlay_bounds(r: CaptureRect) -> Result<(Bounds<Pixels>, f32), String> {
    let d = display_for(Some(r))?;
    Ok((logical_rect(r, &d), d.scale_x as f32))
}

fn layout(
    page: Page,
    d: &DisplayMapping,
    anchor: Option<CaptureRect>,
    source: Option<(u32, u32)>,
    controls: Size<Pixels>,
) -> Bounds<Pixels> {
    let work = d.logical;
    let left = work.x as f32 + 8.;
    let top = work.y as f32 + 8.;
    let available_w = (work.width as f32 - 16.).max(1.);
    let available_h = (work.height as f32 - 16.).max(1.);
    let r = anchor.map(|r| logical_rect(r, d));
    let (w, h) = match page {
        Page::Preview => {
            let (sw, sh) = source.unwrap_or((640, 360));
            let aspect = sw.max(1) as f32 / sh.max(1) as f32;
            let wanted = r.map_or(sw as f32, |r| r.size.width.as_f32());
            let video_w = wanted
                .max(240.)
                .min(available_w)
                .min((available_h - 112.).max(1.) * aspect);
            (video_w.max(620.), (video_w / aspect).max(144.) + 112.)
        }
        Page::Configure => (472., 360.),
        Page::Preparing => (340., 52.),
        Page::QuickSave => (460., 100.),
        _ => (controls.width.as_f32(), controls.height.as_f32()),
    };
    let (w, h) = (w.min(available_w), h.min(available_h));
    let (x, y) = if let Some(r) = r {
        if page == Page::Preview {
            (
                r.origin.x.as_f32() + (r.size.width.as_f32() - w) / 2.,
                r.origin.y.as_f32(),
            )
        } else {
            let below = r.bottom().as_f32() + 10.;
            let above = r.top().as_f32() - h - 10.;
            (
                r.right().as_f32() - w,
                if below + h > top + available_h && above >= top {
                    above
                } else {
                    below
                },
            )
        }
    } else {
        (left + (available_w - w) / 2., top + (available_h - h) / 2.)
    };
    Bounds::new(
        point(
            px(x.clamp(left, left + (available_w - w))),
            px(y.clamp(top, top + (available_h - h))),
        ),
        size(px(w), px(h)),
    )
}

impl RecordingWindow {
    pub(super) fn position_window(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(task) = self.place_for(self.page, w, cx)? {
            task.detach();
        }
        Ok(())
    }
    pub(super) fn place_for(
        &mut self,
        page: Page,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<Task<Result<(), String>>>, String> {
        let controls = if self.active() {
            self.live_size()
        } else {
            size(px(0.), px(0.))
        };
        if self.placement == Some((page, controls)) {
            return Ok(None);
        }
        let display = display_for(self.anchor)?;
        let mut scale = display.scale_x as f32;
        let mut bounds = layout(
            page,
            &display,
            self.anchor,
            self.source.as_ref().map(|s| (s.width, s.height)),
            controls,
        );
        if let Some(screen) = cx.displays().into_iter().find(|d| {
            let b = d.bounds();
            (b.left().as_f32() - display.logical.x as f32).abs() < 2.
                && (b.top().as_f32() - display.logical.y as f32).abs() < 2.
        }) {
            let work = screen.visible_bounds();
            let margin = px(6.);
            bounds.size.width = bounds
                .size
                .width
                .min((work.size.width - margin * 2.).max(px(1.)));
            bounds.size.height = bounds
                .size
                .height
                .min((work.size.height - margin * 2.).max(px(1.)));
            bounds.origin.x = bounds
                .left()
                .min(work.right() - bounds.size.width - margin)
                .max(work.left() + margin);
            bounds.origin.y = bounds
                .top()
                .min(work.bottom() - bounds.size.height - margin)
                .max(work.top() + margin);
        }
        if self.active()
            && self
                .placement
                .is_some_and(|(page, _)| matches!(page, Page::Recording | Page::Settling))
        {
            scale = w.scale_factor();
            let current = w.bounds();
            let right = current.right();
            let bottom = current.top() + bounds.size.height;
            let screen = w.display(cx).map(|d| d.visible_bounds());
            bounds.origin = point(right - bounds.size.width, current.top());
            if let Some(screen) = screen {
                bounds.origin.x = bounds.origin.x.max(screen.left());
                if bottom > screen.bottom() {
                    bounds.origin.y = (screen.bottom() - bounds.size.height).max(screen.top());
                }
            }
        }
        #[cfg(windows)]
        {
            let hwnd = native_handle(w)?;
            let handle = w.window_handle();
            self.placement_generation += 1;
            let generation = self.placement_generation;
            let key = (page, controls);
            self.placement = Some(key);
            return Ok(Some(cx.spawn(async move |this, cx| {
                let current = cx
                    .update_window(handle, |_, _, cx| {
                        this.read_with(cx, |v, _| {
                            v.placement_generation == generation
                                && v.placement == Some(key)
                                && !stop_requested(v.exiting, v.preparation.as_ref())
                        })
                        .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !current {
                    return Err("Recording placement cancelled".into());
                }
                // Monitor changes synchronously call GPUI. No App borrow may span this call.
                let result = crate::capture_editor::native::place_client(hwnd, bounds, scale);
                cx.update_window(handle, |_, window, cx| {
                    this.update(cx, |v, cx| {
                        if v.placement_generation != generation
                            || v.placement != Some(key)
                            || stop_requested(v.exiting, v.preparation.as_ref())
                        {
                            return Err("Recording placement cancelled".into());
                        }
                        match result {
                            Ok(()) => {
                                window.bounds_changed(cx);
                                Ok(())
                            }
                            Err(error) => {
                                v.placement = None;
                                v.stop(cx);
                                v.notice = Some(error.clone());
                                cx.notify();
                                Err(error)
                            }
                        }
                    })
                    .map_err(|error| error.to_string())?
                })
                .map_err(|error| error.to_string())?
            })));
        }
        #[cfg(target_os = "macos")]
        {
            place(w, bounds, scale, cx)?;
            if let Some(native) = crate::native::handle(w).window() {
                native.setLevel(4);
                native.setHasShadow(false);
                native.setHidesOnDeactivate(false);
            }
            self.placement = Some((page, controls));
            Ok(None)
        }
    }
}

pub(super) fn place(
    w: &mut Window,
    bounds: Bounds<Pixels>,
    scale: f32,
    cx: &mut App,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::capture_editor::native::place_client(native_handle(w)?, bounds, scale)?;
        w.bounds_changed(cx);
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = scale;
        crate::capture_editor::native::place(w, bounds, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn preview_stays_at_selection_and_keeps_controls_on_monitor() {
        let d = DisplayMapping {
            id: 1,
            physical: PixelRect {
                x: -2880,
                y: 0,
                width: 2880,
                height: 1800,
            },
            logical: screen_capture::LogicalRect {
                x: -1440.,
                y: 0.,
                width: 1440.,
                height: 900.,
            },
            scale_x: 2.,
            scale_y: 2.,
        };
        let r = CaptureRect {
            x: -2680,
            y: 200,
            width: 1600,
            height: 900,
        };
        let full = CaptureRect {
            x: -2880,
            y: 0,
            width: 2880,
            height: 1800,
        };
        let small = CaptureRect {
            x: -90,
            y: 1750,
            width: 20,
            height: 20,
        };
        let preview = |r: CaptureRect| {
            layout(
                Page::Preview,
                &d,
                Some(r),
                Some((r.width, r.height)),
                Default::default(),
            )
        };
        assert_eq!(preview(r).origin, point(px(-1340.), px(100.)));
        assert_eq!(preview(r).size, size(px(800.), px(562.)));
        for b in [preview(full), preview(small)] {
            assert!(
                b.left() >= px(-1440.)
                    && b.right() <= px(0.)
                    && b.bottom() <= px(900.)
                    && b.top() >= px(0.)
            );
            assert!(b.size.width >= px(620.));
        }
    }
}
