use crate::capture_annotation::{Point, Rect};
use ameow_next::screen_capture::PixelRect;
use std::time::{Duration, Instant};

pub(super) const CANDIDATE_MS: u64 = 150;
pub(super) const LENS_COLUMNS: u32 = 15;
pub(super) const LENS_ROWS: u32 = 9;
pub(super) const LENS_CELL: u32 = 10;
pub(super) const PANEL_SIZE: [f32; 2] = [168., 144.];
pub(super) const BADGE_HEIGHT: f32 = 22.;

pub(super) fn lens_bgra(source: &crate::capture_annotation::ImageData, x: u32, y: u32) -> Vec<u8> {
    let stride = (LENS_COLUMNS * LENS_CELL * 4) as usize;
    let mut pixels = Vec::with_capacity(stride * (LENS_ROWS * LENS_CELL) as usize);
    for row in 0..LENS_ROWS {
        let sy = (y + row)
            .saturating_sub(LENS_ROWS / 2)
            .min(source.height - 1);
        let start = pixels.len();
        pixels.resize(start + stride * 2, 0);
        for col in 0..LENS_COLUMNS {
            let sx = (x + col)
                .saturating_sub(LENS_COLUMNS / 2)
                .min(source.width - 1);
            let at = ((sy * source.width + sx) * 4) as usize;
            let [r, g, b, a] = source.rgba[at..at + 4].try_into().unwrap();
            let luminance = u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114;
            let guide = if luminance >= 128_000 { 0 } else { 255 };
            let tint = |c| ((u16::from(c) * 3 + guide) / 4) as u8;
            let grid = [tint(b), tint(g), tint(r), a];
            let cell = start + (col * LENS_CELL * 4) as usize;
            let end = cell + LENS_CELL as usize * 4;
            pixels[cell..end].as_chunks_mut::<4>().0.fill(grid);
            pixels[cell + stride..end + stride]
                .as_chunks_mut::<4>()
                .0
                .fill([b, g, r, a]);
            pixels[cell + stride..cell + stride + 4].copy_from_slice(&grid);
        }
        for _ in 2..LENS_CELL {
            pixels.extend_from_within(start + stride..start + stride * 2);
        }
    }
    pixels
}

#[test]
fn lens_repeats_clamped_source_cells_and_only_tints_grid_lines() {
    let source = crate::capture_annotation::ImageData {
        width: 2,
        height: 1,
        rgba: vec![12, 24, 36, 255, 252, 240, 228, 255],
    };
    let pixels = lens_bgra(&source, 0, 0);
    let width = LENS_COLUMNS * LENS_CELL;
    assert_eq!(pixels.len(), (width * LENS_ROWS * LENS_CELL * 4) as usize);
    for (i, pixel) in pixels.chunks_exact(4).enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let grid = x % LENS_CELL == 0 || y % LENS_CELL == 0;
        let expected = match (x / LENS_CELL <= LENS_COLUMNS / 2, grid) {
            (true, false) => [36, 24, 12, 255],
            (true, true) => [90, 81, 72, 255],
            (false, false) => [228, 240, 252, 255],
            (false, true) => [171, 180, 189, 255],
        };
        assert_eq!(pixel, expected);
    }
}

pub(super) fn badge_anchor([x, y, _, height]: [f32; 4], viewport_height: f32) -> [f32; 2] {
    let top = if y >= BADGE_HEIGHT + 6. {
        y - BADGE_HEIGHT - 4.
    } else {
        (y + height + 4.).min((viewport_height - BADGE_HEIGHT - 8.).max(0.))
    };
    [x.max(8.), top]
}

pub(super) fn pixel_bounds(
    rect: Rect,
    source_size: [u32; 2],
    desktop_origin: [i32; 2],
) -> PixelRect {
    let r = rect.clipped(source_size[0], source_size[1]);
    let left = r.x.floor() as u32;
    let top = r.y.floor() as u32;
    let right = (r.x + r.width).ceil().min(source_size[0] as f32) as u32;
    let bottom = (r.y + r.height).ceil().min(source_size[1] as f32) as u32;
    PixelRect {
        x: desktop_origin[0] + left as i32,
        y: desktop_origin[1] + top as i32,
        width: right - left,
        height: bottom - top,
    }
}

pub(super) fn resize_from_outside(original: Rect, start: Point, pointer: Point) -> Rect {
    fn axis(low: f32, size: f32, start: f32, pointer: f32) -> (f32, f32) {
        let high = low + size;
        if start < low {
            let edge = pointer.min(high - 1.);
            (edge, high - edge)
        } else if start > high {
            (low, pointer.max(low + 1.) - low)
        } else {
            (low, size)
        }
    }
    let (x, width) = axis(original.x, original.width, start.x, pointer.x);
    let (y, height) = axis(original.y, original.height, start.y, pointer.y);
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub(super) fn panel_origin(
    pointer: [f32; 2],
    viewport: [f32; 2],
    selection: Option<[f32; 4]>,
) -> [f32; 2] {
    const GAP: f32 = 22.;
    let sides = |axis: usize| {
        let after = pointer[axis] + GAP;
        let before = pointer[axis] - GAP - PANEL_SIZE[axis];
        let limit = viewport[axis] - PANEL_SIZE[axis] - 8.;
        if after <= limit {
            [after, before]
        } else {
            [before, after]
        }
    };
    let [x, alternate_x] = sides(0);
    let [y, alternate_y] = sides(1);
    let preferred = [x, y];
    if let Some([left, top, width, height]) = selection {
        let [w, h] = PANEL_SIZE;
        let [right, bottom] = [left + width, top + height];
        let clears = |[x, y]: [f32; 2]| {
            x >= 8.
                && y >= 8.
                && x + w <= viewport[0] - 8.
                && y + h <= viewport[1] - 8.
                && (x + w <= left || x >= right || y + h <= top || y >= bottom)
        };
        let corners = [
            preferred,
            [alternate_x, y],
            [x, alternate_y],
            [alternate_x, alternate_y],
        ];
        if let Some(at) = corners.into_iter().find(|&at| clears(at)) {
            return at;
        }
        if let Some((_, at)) = corners
            .into_iter()
            .flat_map(|[x, y]| {
                let edge_x = if x < pointer[0] {
                    x.min(left - w - 4.)
                } else {
                    x.max(right + 4.)
                };
                let edge_y = if y < pointer[1] {
                    y.min(top - h - 4.)
                } else {
                    y.max(bottom + 4.)
                };
                [
                    ((edge_x - x).abs(), [edge_x, y]),
                    ((edge_y - y).abs(), [x, edge_y]),
                ]
            })
            .filter(|(distance, at)| *distance <= GAP * 2. && clears(*at))
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
        {
            return at;
        }
    }
    std::array::from_fn(|axis| {
        let room = (viewport[axis] - PANEL_SIZE[axis]).max(0.);
        let margin = (room / 2.).min(8.);
        preferred[axis].clamp(margin, room - margin)
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ColorFormat {
    #[default]
    Hex,
    Rgb,
}
impl ColorFormat {
    pub fn toggle(&mut self) {
        *self = match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hex,
        };
    }
    pub fn label(self, color: [u8; 3]) -> String {
        match self {
            Self::Hex => format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]),
            Self::Rgb => format!("RGB({}, {}, {})", color[0], color[1], color[2]),
        }
    }
}

pub(super) struct CandidateMotion {
    from: Rect,
    to: Rect,
    started: Instant,
}
impl CandidateMotion {
    pub fn new(from: Rect, to: Rect, now: Instant) -> Self {
        Self {
            from,
            to,
            started: now,
        }
    }
    pub fn sample(&self, now: Instant) -> Rect {
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / Duration::from_millis(CANDIDATE_MS).as_secs_f32())
        .clamp(0., 1.);
        let t = 1. - (1. - t).powi(3);
        Rect {
            x: self.from.x + (self.to.x - self.from.x) * t,
            y: self.from.y + (self.to.y - self.from.y) * t,
            width: self.from.width + (self.to.width - self.from.width) * t,
            height: self.from.height + (self.to.height - self.from.height) * t,
        }
    }
    pub fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < Duration::from_millis(CANDIDATE_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn region() -> Rect {
        Rect {
            x: 100.,
            y: 80.,
            width: 200.,
            height: 120.,
        }
    }
    #[test]
    fn fractional_pixel_bounds_match_export_with_negative_desktop_origin() {
        use crate::capture_annotation::{Document, ImageData};
        let mut doc = Document::new(ImageData {
            width: 64,
            height: 64,
            rgba: vec![255; 64 * 64 * 4],
        })
        .unwrap();
        doc.set_selection(Rect {
            x: 10.75,
            y: 20.25,
            width: 3.5,
            height: 4.5,
        });
        let physical = pixel_bounds(doc.selection, [64, 64], [-1920, -1080]);
        let badge = pixel_bounds(doc.selection, [64, 64], [0, 0]);
        let exported = doc.render().unwrap();
        assert_eq!(
            physical,
            PixelRect {
                x: -1910,
                y: -1060,
                width: 5,
                height: 5
            }
        );
        assert_eq!(
            [badge.width, badge.height],
            [exported.width, exported.height]
        );
        assert_eq!(
            [physical.width, physical.height],
            [exported.width, exported.height]
        );
        assert_eq!(
            pixel_bounds(
                Rect {
                    x: -0.25,
                    y: 63.5,
                    width: 2.,
                    height: 3.
                },
                [64, 64],
                [-1920, -1080]
            ),
            PixelRect {
                x: -1920,
                y: -1017,
                width: 2,
                height: 1
            }
        );
    }
    #[test]
    fn outside_resize_tracks_only_axes_chosen_on_press() {
        let r = region();
        let right = Point::new(350., 120.);
        let top = Point::new(150., 40.);
        let corner = Point::new(50., 240.);
        assert_eq!(
            resize_from_outside(r, right, right),
            Rect { width: 250., ..r }
        );
        assert_eq!(
            resize_from_outside(r, top, Point::new(350., 40.)),
            Rect {
                y: 40.,
                height: 160.,
                ..r
            }
        );
        assert_eq!(
            resize_from_outside(r, corner, corner),
            Rect {
                x: 50.,
                y: 80.,
                width: 250.,
                height: 160.
            }
        );
        assert_eq!(
            resize_from_outside(r, corner, Point::new(175., 150.)),
            Rect {
                x: 175.,
                y: 80.,
                width: 125.,
                height: 70.
            }
        );
    }
    #[test]
    fn outside_resize_crosses_old_edge_and_stops_short_of_fixed_edge() {
        let r = region();
        let start = Point::new(350., 120.);
        assert_eq!(
            resize_from_outside(r, start, Point::new(150., 120.)),
            Rect { width: 50., ..r }
        );
        assert_eq!(
            resize_from_outside(r, start, Point::new(50., 120.)),
            Rect { width: 1., ..r }
        );
    }
    #[test]
    fn magnifier_flips_inside_each_viewport_corner() {
        let viewport = [800., 600.];
        for pointer in [[0., 0.], [799., 0.], [0., 599.], [799., 599.], [400., 300.]] {
            let at = panel_origin(pointer, viewport, None);
            for axis in 0..2 {
                assert!(at[axis] >= 0. && at[axis] + PANEL_SIZE[axis] <= viewport[axis]);
            }
            assert!(
                pointer[0] < at[0]
                    || pointer[0] > at[0] + PANEL_SIZE[0]
                    || pointer[1] < at[1]
                    || pointer[1] > at[1] + PANEL_SIZE[1]
            );
        }
    }
    #[test]
    fn magnifier_prefers_a_quadrant_clear_of_the_target() {
        let at = panel_origin([350., 240.], [900., 640.], Some([300., 64., 500., 500.]));
        assert!(at[0] + PANEL_SIZE[0] <= 300.);
        assert_eq!(at[1], 262.);
        let tiny = panel_origin([80., 70.], [175., 148.], None);
        assert!(tiny[0] >= 0. && tiny[1] >= 0.);
    }
    #[test]
    fn candidate_motion_interrupts_from_presented_rectangle() {
        let now = Instant::now();
        let target = Rect {
            x: 250.,
            width: 100.,
            ..region()
        };
        let motion = CandidateMotion::new(region(), target, now);
        assert_eq!(motion.sample(now), region());
        let midway = now + Duration::from_millis(60);
        let visible = motion.sample(midway);
        let reverse = CandidateMotion::new(visible, region(), midway);
        assert_eq!(reverse.sample(midway), visible);
        assert_eq!(
            motion.sample(now + Duration::from_millis(CANDIDATE_MS)),
            target
        );
        assert!(!motion.active(now + Duration::from_millis(CANDIDATE_MS)));
    }
    #[test]
    fn color_format_keeps_exact_source_channels() {
        let mut format = ColorFormat::default();
        assert_eq!(format.label([0, 128, 255]), "#0080FF");
        format.toggle();
        assert_eq!(format.label([0, 128, 255]), "RGB(0, 128, 255)");
    }
}
