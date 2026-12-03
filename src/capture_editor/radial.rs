use gpui::{RenderImage, point, px};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const DIAMETER: f32 = 216.;
pub const ENTER_MS: u64 = 240;
pub const EXIT_MS: u64 = 110;
pub const REDUCED_MS: u64 = 65;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Arrow,
    Region,
    Pen,
    Text,
    Number,
}
impl Group {
    pub const ALL: [Self; 5] = [
        Self::Arrow,
        Self::Region,
        Self::Pen,
        Self::Text,
        Self::Number,
    ];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|x| *x == self).unwrap()
    }
    pub fn angle(self) -> f32 {
        (-90. + 72. * self.index() as f32).to_radians()
    }
    pub fn label(self, chinese: bool) -> &'static str {
        match (self, chinese) {
            (Self::Arrow, true) => "箭头",
            (Self::Region, true) => "区域",
            (Self::Pen, true) => "画笔",
            (Self::Text, true) => "文字",
            (Self::Number, true) => "序号",
            (Self::Arrow, false) => "Arrow",
            (Self::Region, false) => "Region",
            (Self::Pen, false) => "Pen",
            (Self::Text, false) => "Text",
            (Self::Number, false) => "Number",
        }
    }
}
pub struct Menu {
    pub anchor: [f32; 2],
    pub center: [f32; 2],
    pub active: Option<Group>,
    pub held: bool,
    pub opened: Instant,
    pub closing: Option<Instant>,
    pub close_from: f32,
}
impl Menu {
    pub fn new(anchor: [f32; 2], viewport: [f32; 2]) -> Self {
        let clamp = |v: f32, len: f32| v.max(246.).min((len - 246.).max(246.));
        Self {
            anchor,
            center: [clamp(anchor[0], viewport[0]), clamp(anchor[1], viewport[1])],
            active: None,
            held: true,
            opened: Instant::now(),
            closing: None,
            close_from: 1.,
        }
    }
    pub fn hit(&self, p: [f32; 2], gesture: bool) -> Option<Group> {
        let c = if gesture { self.anchor } else { self.center };
        let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
        let r = dx.hypot(dy);
        if r < if gesture { 24. } else { 54. } {
            return None;
        }
        let angle = (dy.atan2(dx).to_degrees() + 90. + 36.).rem_euclid(360.);
        let group = Group::ALL[((angle / 72.) as usize).min(4)];
        if !gesture && r > [194., 246., 222., 222., 246.][group.index()] {
            return None;
        }
        Some(group)
    }
    pub fn progress(&self, reduced: bool) -> f32 {
        if let Some(start) = self.closing {
            return self.close_from
                * (1.
                    - start.elapsed().as_secs_f32() * 1000.
                        / if reduced { REDUCED_MS } else { EXIT_MS } as f32)
                    .clamp(0., 1.);
        }
        (self.opened.elapsed().as_secs_f32() * 1000.
            / if reduced { REDUCED_MS } else { ENTER_MS } as f32)
            .clamp(0., 1.)
    }
    pub fn animating(&self, reduced: bool) -> bool {
        let elapsed = self.closing.unwrap_or(self.opened).elapsed();
        elapsed
            < Duration::from_millis(if reduced {
                REDUCED_MS
            } else if self.closing.is_some() {
                EXIT_MS
            } else {
                ENTER_MS
            })
    }
}
pub fn ring(active: Option<Group>, progress: f32, night: bool, reduced: bool) -> Arc<RenderImage> {
    let side = 432u32;
    let mut image = image::RgbaImage::new(side, side);
    let base = if night {
        [70., 74., 81.]
    } else {
        [236., 236., 238.]
    };
    for (x, y, p) in image.enumerate_pixels_mut() {
        let dx = x as f32 / 2. - 108.;
        let dy = y as f32 / 2. - 108.;
        let r = dx.hypot(dy);
        let angle = (dy.atan2(dx).to_degrees() + 54.).rem_euclid(360.);
        let revealed = reduced || angle <= progress * 360.;
        let mut color = [0u8; 4];
        if let Some(g) = active {
            let delta = (dy.atan2(dx) - g.angle())
                .sin()
                .atan2((dy.atan2(dx) - g.angle()).cos())
                .abs();
            if delta <= 36f32.to_radians() && r < 106. {
                let alpha = (((r / 108. - 0.15) / 0.40).clamp(0., 1.) * 0.12 * 255.) as u8;
                color = [24, 125, 244, alpha];
            }
        }
        if r >= 104. && r <= 108. && revealed {
            let mix = active
                .map(|g| {
                    let d = (dx - g.angle().cos() * 106.).hypot(dy - g.angle().sin() * 106.);
                    if d < 38. {
                        0.65 + (0.40 - 0.65) * d / 38.
                    } else {
                        0.40 * (1. - (d - 38.) / 38.).clamp(0., 1.)
                    }
                })
                .unwrap_or(0.);
            color = [
                (base[0] * (1. - mix) + 24. * mix) as u8,
                (base[1] * (1. - mix) + 125. * mix) as u8,
                (base[2] * (1. - mix) + 244. * mix) as u8,
                255,
            ];
        }
        if reduced {
            color[3] = (color[3] as f32 * progress) as u8;
        }
        // GPUI RenderImage consumes BGRA.
        *p = image::Rgba([color[2], color[1], color[0], color[3]]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}
pub fn icon(group: Group, active: bool, night: bool) -> Arc<RenderImage> {
    let mut pix = tiny_skia::Pixmap::new(48, 48).unwrap();
    let mut p = tiny_skia::Paint::default();
    if active {
        p.set_color_rgba8(24, 125, 244, 255);
    } else if night {
        p.set_color_rgba8(220, 223, 229, 255);
    } else {
        p.set_color_rgba8(66, 69, 75, 255);
    }
    let mut b = tiny_skia::PathBuilder::new();
    match group {
        Group::Arrow => {
            b.move_to(10., 38.);
            b.line_to(38., 10.);
            b.move_to(16., 10.);
            b.line_to(38., 10.);
            b.line_to(38., 32.);
        }
        Group::Region => {
            b.move_to(8., 10.);
            b.line_to(40., 10.);
            b.line_to(40., 38.);
            b.line_to(8., 38.);
            b.close();
        }
        Group::Pen => {
            b.move_to(10., 38.);
            b.line_to(14., 26.);
            b.line_to(33., 7.);
            b.line_to(41., 15.);
            b.line_to(22., 34.);
            b.close();
            b.move_to(14., 26.);
            b.line_to(22., 34.);
        }
        Group::Text => {
            b.move_to(7., 12.);
            b.line_to(41., 12.);
            b.move_to(24., 12.);
            b.line_to(24., 38.);
            b.move_to(16., 38.);
            b.line_to(32., 38.);
        }
        Group::Number => {
            b.move_to(18., 15.);
            b.line_to(24., 11.);
            b.line_to(24., 37.);
            b.move_to(17., 37.);
            b.line_to(32., 37.);
        }
    }
    let stroke = tiny_skia::Stroke {
        width: 4.,
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Default::default()
    };
    pix.stroke_path(
        &b.finish().unwrap(),
        &p,
        &stroke,
        tiny_skia::Transform::identity(),
        None,
    );
    let mut bytes = pix.take();
    for c in bytes.chunks_exact_mut(4) {
        c.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::from_raw(48, 48, bytes).unwrap(),
    )]))
}
pub fn position(c: [f32; 2], g: Group) -> gpui::Point<gpui::Pixels> {
    point(
        px(c[0] + g.angle().cos() * 106. - 22.),
        px(c[1] + g.angle().sin() * 106. - 22.),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gesture_keeps_original_anchor_at_screen_edge_and_beyond_ring() {
        let m = Menu::new([5., 5.], [800., 600.]);
        assert_ne!(m.anchor, m.center);
        assert_eq!(m.hit([5., -600.], true), Some(Group::Arrow));
        assert_eq!(m.hit([5., 5.], true), None);
    }
    #[test]
    fn ordinary_gap_and_name_share_direction() {
        let m = Menu::new([400., 300.], [900., 700.]);
        for g in Group::ALL {
            for r in [75., 106., 155., 185.] {
                assert_eq!(
                    m.hit(
                        [
                            m.center[0] + g.angle().cos() * r,
                            m.center[1] + g.angle().sin() * r
                        ],
                        false
                    ),
                    Some(g)
                );
            }
        }
        assert_eq!(m.hit([900., 700.], false), None);
    }
}
