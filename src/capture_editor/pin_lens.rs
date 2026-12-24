use gpui::{Bounds, Pixels, Point, Size, point, px, size};

#[derive(Clone, Copy, Debug)]
enum View {
    Thumbnail,
    Crop {
        extent: Size<Pixels>,
        center: Point<Pixels>,
    },
}

/// Temporary window geometry. Bounds must have finite, positive sizes.
/// All coordinates and deltas are logical pixels; DPI is the physical scale factor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lens {
    full: Bounds<Pixels>,
    initial: Bounds<Pixels>,
    dpi: f32,
    view: View,
}

impl Lens {
    pub(super) fn thumbnail(full: Bounds<Pixels>, dpi: f32) -> (Self, Bounds<Pixels>) {
        let dpi = density(dpi);
        let width = full.size.width.as_f32();
        let height = full.size.height.as_f32();
        let scale = (50. / width.max(height)).min(1.);
        let bounds = if scale >= 1. {
            full
        } else {
            let width = snapped_length(width * scale, width, dpi);
            let height = snapped_length(height * scale, height, dpi);
            Bounds::new(
                point(
                    snap(full.origin.x + (full.size.width - width) / 2., dpi),
                    snap(full.origin.y + (full.size.height - height) / 2., dpi),
                ),
                size(width, height),
            )
        };
        (
            Self {
                full,
                initial: bounds,
                dpi,
                view: View::Thumbnail,
            },
            bounds,
        )
    }

    /// The drag endpoints are window-local points, not desktop coordinates.
    pub(super) fn crop(
        full: Bounds<Pixels>,
        at: Point<Pixels>,
        to: Point<Pixels>,
        dpi: f32,
    ) -> Option<(Self, Bounds<Pixels>)> {
        let dpi = density(dpi);
        let region = selection(full.size, at, to, dpi)?;
        let bounds = Bounds::new(full.origin + region.origin, region.size);
        Some((
            Self {
                full,
                initial: bounds,
                dpi,
                view: View::Crop {
                    extent: region.size,
                    center: center(region),
                },
            },
            bounds,
        ))
    }

    /// Crop the visible image again, retaining one full-image restore target.
    /// Like crop, endpoints are local to the current window.
    pub(super) fn recrop(
        &self,
        current: Bounds<Pixels>,
        at: Point<Pixels>,
        to: Point<Pixels>,
    ) -> Option<(Self, Bounds<Pixels>)> {
        let image = self.image(current.size);
        let region = selection(current.size, at, to, self.dpi)?;
        let sx = self.full.size.width / image.size.width;
        let sy = self.full.size.height / image.size.height;
        let selected_center = center(region) - image.origin;
        let bounds = Bounds::new(current.origin + region.origin, region.size);
        Some((
            Self {
                full: self.restore(current, None),
                initial: bounds,
                dpi: self.dpi,
                view: View::Crop {
                    extent: size(region.size.width * sx, region.size.height * sy),
                    center: point(selected_center.x * sx, selected_center.y * sy),
                },
            },
            bounds,
        ))
    }

    // A wheel zoom repositions the little window around the pointer. That
    // movement should not move the place the user will return to with R.
    pub(super) fn reanchor(&mut self, full: Bounds<Pixels>, target: Bounds<Pixels>) {
        self.full = full;
        self.initial = target;
    }

    pub(super) fn at_dpi(mut self, dpi: f32) -> Self {
        let dpi = density(dpi);
        if dpi != self.dpi {
            let ratio = self.dpi / dpi;
            self.full.size = self.full.size.map(|v| v * ratio);
            if let View::Crop { extent, center } = &mut self.view {
                *extent = extent.map(|v| v * ratio);
                *center = point(center.x * ratio, center.y * ratio);
            }
            self.dpi = dpi;
        }
        self
    }

    pub(super) fn restore(
        &self,
        current: Bounds<Pixels>,
        work: Option<Bounds<Pixels>>,
    ) -> Bounds<Pixels> {
        let movement = current.origin - self.initial.origin;
        let epsilon = 0.51 / self.dpi;
        if movement.x.as_f32().abs() <= epsilon && movement.y.as_f32().abs() <= epsilon {
            return self.full;
        }
        let image = self.image(current.size);
        let center_x =
            (current.size.width / 2. - image.origin.x).as_f32() / image.size.width.as_f32();
        let center_y =
            (current.size.height / 2. - image.origin.y).as_f32() / image.size.height.as_f32();
        let mut origin = point(
            snap(
                current.origin.x + current.size.width / 2. - self.full.size.width * center_x,
                self.dpi,
            ),
            snap(
                current.origin.y + current.size.height / 2. - self.full.size.height * center_y,
                self.dpi,
            ),
        );
        if let Some(work) = work {
            origin.x = contained_origin(
                origin.x,
                self.full.size.width,
                work.origin.x,
                work.size.width,
            );
            origin.y = contained_origin(
                origin.y,
                self.full.size.height,
                work.origin.y,
                work.size.height,
            );
        }
        Bounds::new(origin, self.full.size)
    }

    /// Bounds of the full image in the viewport. The caller clips its window.
    pub(super) fn image(&self, viewport: Size<Pixels>) -> Bounds<Pixels> {
        match self.view {
            View::Thumbnail => Bounds::new(Point::default(), viewport),
            View::Crop { extent, center } => {
                let scale = (viewport.width.as_f32() / extent.width.as_f32())
                    .max(viewport.height.as_f32() / extent.height.as_f32());
                let image = size(
                    (self.full.size.width * scale).max(viewport.width),
                    (self.full.size.height * scale).max(viewport.height),
                );
                Bounds::new(
                    point(
                        (viewport.width / 2. - center.x * scale)
                            .clamp((viewport.width - image.width).min(px(0.)), px(0.)),
                        (viewport.height / 2. - center.y * scale)
                            .clamp((viewport.height - image.height).min(px(0.)), px(0.)),
                    ),
                    image,
                )
            }
        }
    }

    pub(super) fn pan(&mut self, delta: Point<Pixels>, viewport: Size<Pixels>) {
        if !self.is_crop() || !delta.x.as_f32().is_finite() || !delta.y.as_f32().is_finite() {
            return;
        }
        let image = self.image(viewport);
        let scale = image.size.width.as_f32() / self.full.size.width.as_f32();
        if !scale.is_finite() || scale <= 0. {
            return;
        }
        let x = (image.origin.x + delta.x)
            .clamp((viewport.width - image.size.width).min(px(0.)), px(0.));
        let y = (image.origin.y + delta.y)
            .clamp((viewport.height - image.size.height).min(px(0.)), px(0.));
        if let View::Crop { center, .. } = &mut self.view {
            *center = point(
                (viewport.width / 2. - x) / scale,
                (viewport.height / 2. - y) / scale,
            );
        }
    }

    pub(super) fn is_crop(&self) -> bool {
        matches!(self.view, View::Crop { .. })
    }
}

fn density(dpi: f32) -> f32 {
    if dpi.is_finite() && dpi > 0. { dpi } else { 1. }
}
fn snap(value: Pixels, dpi: f32) -> Pixels {
    px((value.as_f32() * dpi).round() / dpi)
}
fn snapped_length(value: f32, limit: f32, dpi: f32) -> Pixels {
    px(((value * dpi).round_ties_even().max(1.) / dpi).min(limit))
}
fn center(bounds: Bounds<Pixels>) -> Point<Pixels> {
    point(
        bounds.origin.x + bounds.size.width / 2.,
        bounds.origin.y + bounds.size.height / 2.,
    )
}
fn contained_origin(origin: Pixels, extent: Pixels, start: Pixels, available: Pixels) -> Pixels {
    if extent <= available {
        origin.clamp(start, start + available - extent)
    } else {
        start
    }
}
fn selection(
    viewport: Size<Pixels>,
    at: Point<Pixels>,
    to: Point<Pixels>,
    dpi: f32,
) -> Option<Bounds<Pixels>> {
    let values = [
        viewport.width.as_f32(),
        viewport.height.as_f32(),
        at.x.as_f32(),
        at.y.as_f32(),
        to.x.as_f32(),
        to.y.as_f32(),
    ];
    if values.iter().any(|value| !value.is_finite()) || values[0] <= 0. || values[1] <= 0. {
        return None;
    }
    let left = at.x.as_f32().min(to.x.as_f32()).clamp(0., values[0]);
    let top = at.y.as_f32().min(to.y.as_f32()).clamp(0., values[1]);
    let right = at.x.as_f32().max(to.x.as_f32()).clamp(0., values[0]);
    let bottom = at.y.as_f32().max(to.y.as_f32()).clamp(0., values[1]);
    if (right - left) * dpi < 1. || (bottom - top) * dpi < 1. {
        return None;
    }
    let left = (left * dpi).floor() / dpi;
    let top = (top * dpi).floor() / dpi;
    let right = ((right * dpi).ceil() / dpi).min(values[0]);
    let bottom = ((bottom * dpi).ceil() / dpi).min(values[1]);
    Some(Bounds::new(
        point(px(left), px(top)),
        size(px(right - left), px(bottom - top)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }
    fn close(actual: Pixels, expected: f32) {
        assert!(
            (actual.as_f32() - expected).abs() < 0.001,
            "{actual:?} != {expected}"
        );
    }
    fn covers(image: Bounds<Pixels>, viewport: Size<Pixels>) {
        assert!(image.origin.x <= px(0.) && image.origin.y <= px(0.));
        assert!(image.right() >= viewport.width && image.bottom() >= viewport.height);
    }

    #[test]
    fn thumbnail_keeps_the_whole_image_centered_and_never_enlarges_small_images() {
        let full = bounds(-830., -260., 800., 400.);
        let (lens, small) = Lens::thumbnail(full, 1.25);
        // At 125%, choose 62 by 31 physical pixels rather than stretching 63 by 31.
        close(small.size.width, 49.6);
        close(small.size.height, 24.8);
        assert!((center(small).x - center(full).x).as_f32().abs() <= 0.401);
        assert!((center(small).y - center(full).y).as_f32().abs() <= 0.401);
        let image = lens.image(small.size);
        assert!(image.origin.x >= px(0.) && image.origin.y >= px(0.));
        assert!(image.right() <= small.size.width && image.bottom() <= small.size.height);
        close(image.size.width, image.size.height.as_f32() * 2.);
        assert_eq!(
            lens.restore(small, Some(bounds(0., 0., 1920., 1080.))),
            full
        );
        let tiny = bounds(-20.25, 30.75, 30.5, 8.25);
        let (lens, small) = Lens::thumbnail(tiny, 2.);
        assert_eq!(small, tiny);
        assert_eq!(lens.restore(small, None), tiny);
    }
    #[test]
    fn crop_uses_local_coordinates_clips_reversed_drags_and_restores_exactly() {
        let full = bounds(-600.25, -200.5, 400., 240.);
        let (lens, cropped) = Lens::crop(
            full,
            point(px(180.2), px(90.1)),
            point(px(-12.), px(20.3)),
            2.,
        )
        .unwrap();
        assert_eq!(cropped, bounds(-600.25, -180.5, 180.5, 70.5));
        let image = lens.image(cropped.size);
        assert_eq!(image.origin, point(px(0.), px(-20.)));
        assert_eq!(image.size, full.size);
        assert_eq!(lens.restore(cropped, None), full);
        assert!(Lens::crop(full, point(px(1.), px(1.)), point(px(1.1), px(20.)), 2.).is_none());
        assert!(Lens::crop(full, point(px(500.), px(1.)), point(px(600.), px(20.)), 2.).is_none());
    }
    #[test]
    fn moved_views_expand_near_the_image_and_stay_in_the_work_area() {
        let full = bounds(100., 100., 400., 200.);
        let (lens, small) = Lens::thumbnail(full, 2.);
        let moved = Bounds::new(small.origin + point(px(30.), px(-20.)), small.size);
        assert_eq!(lens.restore(moved, None), bounds(130., 80., 400., 200.));
        let work = bounds(-900., -400., 500., 300.);
        assert_eq!(
            lens.restore(moved, Some(work)),
            bounds(-800., -300., 400., 200.)
        );
        let (crop, region) = Lens::crop(
            full,
            point(px(100.), px(40.)),
            point(px(240.), px(120.)),
            1.,
        )
        .unwrap();
        let moved = Bounds::new(region.origin + point(px(60.), px(20.)), region.size);
        assert_eq!(crop.restore(moved, None), bounds(160., 120., 400., 200.));
        assert_eq!(
            crop.restore(moved, Some(bounds(0., 0., 200., 100.))).origin,
            point(px(0.), px(0.))
        );
    }
    #[test]
    fn crop_panning_and_temporary_zoom_never_reveal_blank_space() {
        let full = bounds(50., 60., 500., 300.);
        let (mut lens, crop) = Lens::crop(
            full,
            point(px(100.), px(50.)),
            point(px(300.), px(150.)),
            1.5,
        )
        .unwrap();
        lens.pan(point(px(30.), px(-10.)), crop.size);
        assert_eq!(lens.image(crop.size).origin, point(px(-70.), px(-60.)));
        for viewport in [crop.size, size(px(400.), px(200.)), size(px(900.), px(40.))] {
            for delta in [
                point(px(10000.), px(10000.)),
                point(px(-10000.), px(-10000.)),
            ] {
                lens.pan(delta, viewport);
                covers(lens.image(viewport), viewport);
            }
        }
        assert_eq!(lens.restore(crop, None), full);
    }
    #[test]
    fn repeated_crop_uses_the_visible_image_and_keeps_one_restore_target() {
        let full = bounds(-500., 80., 400., 240.);
        let (lens, first) =
            Lens::crop(full, point(px(80.), px(40.)), point(px(280.), px(160.)), 1.).unwrap();
        let (mut lens, second) = lens
            .recrop(first, point(px(20.), px(10.)), point(px(100.), px(60.)))
            .unwrap();
        assert_eq!(second, bounds(-400., 130., 80., 50.));
        assert_eq!(lens.image(second.size).origin, point(px(-100.), px(-50.)));
        lens.pan(point(px(10.), px(10.)), second.size);
        assert_eq!(lens.restore(second, None), full);
        let moved = Bounds::new(second.origin + point(px(20.), px(20.)), second.size);
        let (lens, third) = lens
            .recrop(moved, point(px(0.), px(0.)), point(px(40.), px(30.)))
            .unwrap();
        assert_eq!(lens.restore(third, None), bounds(-470., 110., 400., 240.));
    }

    #[test]
    fn temporary_zoom_is_not_a_drag_and_moving_to_new_dpi_keeps_source_scale() {
        let full = bounds(-950., 40., 800., 490.);
        let (mut lens, small) = Lens::thumbnail(full, 1.);
        let zoomed = bounds(
            small.left().as_f32() - 3.,
            small.top().as_f32() - 4.,
            55.,
            34.,
        );
        lens.reanchor(full, zoomed);
        assert_eq!(lens.restore(zoomed, None), full);
        let next = lens.at_dpi(2.).restore(
            bounds(1020., 725., 55., 34.),
            Some(bounds(0., 0., 1080., 768.)),
        );
        assert_eq!(next, bounds(680., 523., 400., 245.));
    }
    #[test]
    fn thumbnail_pixel_rounding_and_zoom_keep_the_full_image_visible() {
        for dpi in [1., 1.25, 1.5, 2.] {
            for (width, height) in [(800., 400.), (400., 800.), (10000., 2.)] {
                let full = bounds(-901.25, 70.25, width, height);
                let (mut lens, small) = Lens::thumbnail(full, dpi);
                assert!(
                    small.size.width <= full.size.width && small.size.height <= full.size.height
                );
                assert!(
                    (small.size.width.max(small.size.height).as_f32() - 50.).abs()
                        <= 0.5 / dpi + 0.001
                );
                let unchanged = lens.image(small.size);
                lens.pan(point(px(40.), px(-20.)), small.size);
                assert_eq!(lens.image(small.size), unchanged);
                let zoomed = small.size.map(|value| value * 2.);
                let image = lens.image(zoomed);
                assert!(image.origin.x >= px(0.) && image.origin.y >= px(0.));
                assert!(image.right() <= zoomed.width && image.bottom() <= zoomed.height);
                assert_eq!(lens.restore(small, None), full);
            }
        }
    }
}
