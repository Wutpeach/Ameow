use super::{RadialItem, RadialLayout};
use gpui::RenderImage;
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
    Mosaic,
}
impl Group {
    pub const ALL: [Self; 5] = [
        Self::Arrow,
        Self::Region,
        Self::Pen,
        Self::Text,
        Self::Number,
    ];
    // The five numeric shortcuts and radial indices retain their original order.
    pub const BUTTONS: [Self; 6] = [
        Self::Arrow,
        Self::Region,
        Self::Pen,
        Self::Mosaic,
        Self::Text,
        Self::Number,
    ];
    pub fn slot(self) -> usize {
        Self::BUTTONS.iter().position(|g| *g == self).unwrap()
    }
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn from_item(item: RadialItem) -> Option<Self> {
        Self::ALL.get(item.index()).copied()
    }
    pub fn label(self, chinese: bool) -> &'static str {
        match (self, chinese) {
            (Self::Arrow, true) => "箭头",
            (Self::Region, true) => "形状",
            (Self::Mosaic, true) => "马赛克",
            (Self::Pen, true) => "画笔",
            (Self::Text, true) => "文字",
            (Self::Number, true) => "序号",
            (Self::Arrow, false) => "Arrow",
            (Self::Region, false) => "Shape",
            (Self::Mosaic, false) => "Mosaic",
            (Self::Pen, false) => "Pen",
            (Self::Text, false) => "Text",
            (Self::Number, false) => "Number",
        }
    }
}
pub struct Menu {
    pub anchor: [f32; 2],
    pub center: [f32; 2],
    pub active: Option<RadialItem>,
    pub layout: RadialLayout,
    pub chinese: bool,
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
            layout: RadialLayout::default(),
            chinese: true,
            held: true,
            opened: Instant::now(),
            closing: None,
            close_from: 1.,
        }
    }
    pub fn hit(&self, p: [f32; 2], gesture: bool) -> Option<RadialItem> {
        let c = if gesture { self.anchor } else { self.center };
        let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
        if !gesture {
            for (slot, item) in self.layout.0.into_iter().enumerate() {
                let Some(item) = item else { continue };
                let [x, y, width, height] = label_bounds(slot, self.chinese);
                if dx >= x && dx <= x + width && dy >= y && dy <= y + height {
                    return Some(item);
                }
            }
        }
        self.layout.hit(
            dx,
            dy,
            if gesture { 24. } else { 54. },
            if gesture { f32::INFINITY } else { 194. },
        )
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
pub fn label_bounds(slot: usize, chinese: bool) -> [f32; 4] {
    let a = RadialLayout::angle(slot);
    let x = a.cos() * 106.;
    let y = a.sin() * 106.;
    let width = if chinese { 90. } else { 104. };
    let (x, y) = if slot == 0 {
        (x - width / 2., y - 62.)
    } else if slot == 4 {
        (x - width / 2., y + 32.)
    } else if slot < 4 {
        (x + 30., y - 15.)
    } else {
        (x - width - 30., y - 15.)
    };
    [x, y, width, 30.]
}
pub fn ring(active: Option<usize>, progress: f32, night: bool, reduced: bool) -> Arc<RenderImage> {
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
            let delta = (dy.atan2(dx) - RadialLayout::angle(g))
                .sin()
                .atan2((dy.atan2(dx) - RadialLayout::angle(g)).cos())
                .abs();
            if delta <= 22.5f32.to_radians() && r < 106. {
                let alpha = (((r / 108. - 0.15) / 0.40).clamp(0., 1.) * 0.12 * 255.) as u8;
                color = [24, 125, 244, alpha];
            }
        }
        if r >= 104. && r <= 108. && revealed {
            let mix = active
                .map(|g| {
                    let a = RadialLayout::angle(g);
                    let d = (dx - a.cos() * 106.).hypot(dy - a.sin() * 106.);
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
pub fn item_icon(item: RadialItem, active: bool, night: bool) -> Arc<RenderImage> {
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
    match item {
        RadialItem::Arrow => {
            b.move_to(10., 38.);
            b.line_to(38., 10.);
            b.move_to(16., 10.);
            b.line_to(38., 10.);
            b.line_to(38., 32.);
        }
        RadialItem::Region => {
            b.move_to(8., 10.);
            b.line_to(40., 10.);
            b.line_to(40., 38.);
            b.line_to(8., 38.);
            b.close();
        }
        RadialItem::Pen => {
            b.move_to(10., 38.);
            b.line_to(14., 26.);
            b.line_to(33., 7.);
            b.line_to(41., 15.);
            b.line_to(22., 34.);
            b.close();
            b.move_to(14., 26.);
            b.line_to(22., 34.);
        }
        RadialItem::Text => {
            b.move_to(7., 12.);
            b.line_to(41., 12.);
            b.move_to(24., 12.);
            b.line_to(24., 38.);
            b.move_to(16., 38.);
            b.line_to(32., 38.);
        }
        RadialItem::Number => {
            b.move_to(18., 15.);
            b.line_to(24., 11.);
            b.line_to(24., 37.);
            b.move_to(17., 37.);
            b.line_to(32., 37.);
        }
        RadialItem::Copy | RadialItem::PinCopy => {
            b.move_to(16., 16.);
            b.line_to(40., 16.);
            b.line_to(40., 40.);
            b.line_to(16., 40.);
            b.close();
            b.move_to(30., 8.);
            b.line_to(8., 8.);
            b.line_to(8., 30.);
            if item == RadialItem::PinCopy {
                b.move_to(24., 24.);
                b.line_to(32., 24.);
                b.move_to(28., 20.);
                b.line_to(28., 28.);
            }
        }
        RadialItem::Pin => {
            b.move_to(28., 8.);
            b.line_to(40., 20.);
            b.line_to(30., 24.);
            b.line_to(26., 34.);
            b.line_to(14., 22.);
            b.line_to(24., 18.);
            b.close();
            b.move_to(20., 28.);
            b.line_to(8., 40.);
        }
        RadialItem::Save | RadialItem::SaveAs => {
            b.move_to(8., 8.);
            b.line_to(32., 8.);
            b.line_to(40., 16.);
            b.line_to(40., 40.);
            b.line_to(8., 40.);
            b.close();
            b.move_to(16., 8.);
            b.line_to(16., 20.);
            b.line_to(30., 20.);
            b.line_to(30., 8.);
            b.move_to(16., 40.);
            b.line_to(16., 28.);
            b.line_to(32., 28.);
            b.line_to(32., 40.);
            if item == RadialItem::SaveAs {
                b.move_to(36., 4.);
                b.line_to(44., 4.);
                b.move_to(40., 0.);
                b.line_to(40., 8.);
            }
        }
        RadialItem::Close => {
            b.move_to(12., 12.);
            b.line_to(36., 36.);
            b.move_to(36., 12.);
            b.line_to(12., 36.);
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
        if c[3] > 0 {
            for channel in 0..3 {
                c[channel] = (u32::from(c[channel]) * 255 / u32::from(c[3])).min(255) as u8;
            }
        }
        c.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::from_raw(48, 48, bytes).unwrap(),
    )]))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gesture_keeps_original_anchor_at_screen_edge_and_beyond_ring() {
        let m = Menu::new([5., 5.], [800., 600.]);
        assert_ne!(m.anchor, m.center);
        assert_eq!(m.hit([5., -600.], true), Some(RadialItem::Arrow));
        assert_eq!(m.hit([5., 5.], true), None);
    }
    #[test]
    fn ordinary_gap_and_name_share_direction() {
        let m = Menu::new([400., 300.], [900., 700.]);
        for slot in 0..8 {
            for r in [75., 106., 155., 185.] {
                assert_eq!(
                    m.hit(
                        [
                            m.center[0] + RadialLayout::angle(slot).cos() * r,
                            m.center[1] + RadialLayout::angle(slot).sin() * r
                        ],
                        false
                    ),
                    m.layout.0[slot]
                );
            }
        }
        assert_eq!(m.hit([900., 700.], false), None);
    }
    #[test]
    fn every_populated_name_and_number_selects_its_slot() {
        for chinese in [true, false] {
            let mut menu = Menu::new([400., 300.], [1000., 800.]);
            menu.chinese = chinese;
            for (slot, item) in RadialItem::ALL.into_iter().take(8).enumerate() {
                menu.layout = menu.layout.placed(item, slot);
            }
            for slot in 0..8 {
                let [x, y, width, height] = label_bounds(slot, chinese);
                assert_eq!(
                    menu.hit(
                        [
                            menu.center[0] + x + width / 2.,
                            menu.center[1] + y + height / 2.
                        ],
                        false
                    ),
                    menu.layout.0[slot]
                );
            }
        }
    }
}
