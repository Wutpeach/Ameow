use gpui::RenderImage;
use std::sync::Arc;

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
pub fn icon(item: Group, active: bool, night: bool) -> Arc<RenderImage> {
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
        Group::Mosaic => {
            unreachable!("Mosaic uses its toolbar SVG");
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
