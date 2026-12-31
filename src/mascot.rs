//! One prepared 60px rig and one composed frame, using the existing raster stack.
use crate::{mascot_motion::{Idle, Pose}, mascot_reveal::Scene, mascot_scene::Prepared, model::Geometry, tokens::Palette};
use gpui::*;
use std::sync::Arc;
use tiny_skia::{Pixmap, Transform};
use crate::mascot_layers::Parts;
use ameow_next::cat_appearance::CatAppearance;

pub struct Mascot {
    idle: Idle,
    appearance: CatAppearance,
    appearance_changed: bool,
    pub pose: Pose,
    prepared: Option<(Pose, bool, f32, Pixmap)>,
    scene_prepared: Option<(Pose, bool, f32, Prepared)>,
    cache: Option<(Pose, bool, f32, SurfaceFrame, f32, Scene, Arc<RenderImage>)>,
    pub raster_us: u128,
    pub prepare_us: u128,
}
impl Mascot {
    pub fn new(seed: u64) -> Self {
        Self { idle: Idle::new(seed), appearance: CatAppearance::Classic, appearance_changed: false, pose: Pose::default(), prepared: None, scene_prepared: None, cache: None, raster_us: 0, prepare_us: 0 }
    }
    pub fn set_appearance(&mut self, appearance: CatAppearance) {
        if self.appearance == appearance { return; }
        self.appearance = appearance;
        self.appearance_changed = true;
        self.prepared = None;
        self.scene_prepared = None;
        self.pose = Pose::default();
    }
    pub fn pointer(&mut self, local: Option<[f32; 2]>, now: u64) {
        if !crate::mascot_layers::is_crayon(self.appearance) { self.idle.pointer(local, now); }
    }
    pub fn sample(&mut self, now: u64, visible: bool, reduced: bool) -> Option<u64> {
        let (pose, delay) = self.idle.sample(now, visible, reduced || crate::mascot_layers::is_crayon(self.appearance));
        self.pose = pose;
        delay
    }
    pub fn image(&mut self, night: bool, frame: SurfaceFrame, alpha: f32, scene: Scene, window: &mut Window, cx: &App) -> Arc<RenderImage> {
        let scale = window.scale_factor();
        self.prepare_us = 0;
        if let Some((pose, cached_night, cached_scale, cached_frame, cached_alpha, cached_scene, image)) = &self.cache {
            if !self.appearance_changed && *pose == self.pose && *cached_night == night && *cached_scale == scale && *cached_frame == frame && *cached_alpha == alpha && *cached_scene == scene {
                self.raster_us = 0;
                return image.clone();
            }
        }
        let started = std::time::Instant::now();
        let pixels = self.compose_frame(night, frame, alpha, scene, scale, &cx.svg_renderer());
        let side = pixels.width();
        let bytes = straight_bgra(pixels);
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(side, side, bytes).expect("surface pixels"))]));
        self.raster_us = started.elapsed().as_micros();
        if let Some((_, _, _, _, _, _, previous)) = self.cache.take() { let _ = window.drop_image(previous); }
        self.cache = Some((self.pose, night, scale, frame, alpha, scene, image.clone()));
        self.appearance_changed = false;
        image
    }
    pub(crate) fn compose_frame(&mut self, night: bool, frame: SurfaceFrame, alpha: f32, scene: Scene, scale: f32, renderer: &SvgRenderer) -> Pixmap {
        let started = std::time::Instant::now();
        self.prepare_us = 0;
        if crate::mascot_layers::is_crayon(self.appearance) {
            if !self.prepared.as_ref().is_some_and(|(_, n, s, _)| *n == night && *s == scale) {
                let rgba = crayon_pixels(self.appearance, night);
                let side = (60. * scale * 2.).round() as u32;
                let mut canvas = image::RgbaImage::new(side, side);
                let cat_side = (side as f32 * 44. / 60.).round() as u32;
                let cat = image::imageops::resize(&rgba, cat_side, cat_side, image::imageops::FilterType::Lanczos3);
                image::imageops::overlay(&mut canvas, &cat, ((side-cat_side)/2) as i64, ((side-cat_side)/2) as i64);
                for pixel in canvas.pixels_mut() { pixel.0.swap(0,2); }
                let source = RenderImage::new(vec![image::Frame::new(canvas)]);
                self.prepared = Some((Pose::default(),night,scale,prepared_pixels(&source)));
            }
            // Scale only the cached portrait around its own resting center.
            let offset_y = if self.appearance == CatAppearance::Jojo { 3. } else { 0. };
            return frame.compose_offset(self.prepared.as_ref().map(|(_,_,_,p)|p), alpha, night, scale, offset_y, scene.art_scale);
        }
        let resting = scene == crate::mascot_reveal::scene(1.) && frame.surface <= 60.;
        if alpha > 0. && resting && !self.prepared.as_ref().is_some_and(|(pose, n, s, _)| *pose == self.pose && *n == night && *s == scale) {
            let svg = self.rig(night);
            let source = renderer.render_single_frame(svg.as_bytes(), scale).expect("embedded Mascot rig");
            self.prepared = Some((self.pose, night, scale, prepared_pixels(&source)));
            self.prepare_us = started.elapsed().as_micros();
        } else if alpha > 0. && !resting && !self.scene_prepared.as_ref().is_some_and(|(pose, n, s, _)| *pose == self.pose && *n == night && *s == scale) {
            let svg = self.rig(night);
            let parts = Parts::new(&svg);
            let render = |body| renderer.render_single_frame(parts.document(body).as_bytes(), scale).expect("approved Mascot layer");
            if let Some((pose, _, _, layers)) = self.scene_prepared.as_mut().filter(|(_, n, s, _)| *n == night && *s == scale) {
                layers.update(render(parts.head), render(parts.paws));
                *pose = self.pose;
            } else {
                self.scene_prepared = Some((self.pose, night, scale, Prepared::new(render(parts.head), render(parts.perch), render(parts.paws))));
            }
            self.prepare_us = started.elapsed().as_micros();
        }
        if resting {
            frame.compose(self.prepared.as_ref().map(|(_, _, _, pixels)| pixels), alpha, night, scale)
        } else {
            let mut pixels = frame.background(night, scale);
            paint_coat_background(&mut pixels, frame, self.appearance, scale);
            if alpha > 0. {
                if let Some((_, _, _, prepared)) = &self.scene_prepared { prepared.paint(&mut pixels, frame, scene, alpha, scale); }
            }
            frame.apply_mask(&mut pixels, scale);
            pixels
        }
    }
    fn rig(&self, night: bool) -> String {
        let mut svg = crate::mascot_layers::rig_source(crate::mascot_layers::classic_source(self.appearance, night, false), self.pose, night || self.appearance != CatAppearance::Classic);
        let backdrop = match self.appearance {
            CatAppearance::AmeowBlue => Some(r##"<defs><linearGradient id="coat" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#008dff"/><stop offset="0.58" stop-color="#0053b6"/><stop offset="1" stop-color="#003477"/></linearGradient></defs><circle cx="30" cy="30" r="30" fill="url(#coat)"/>"##),
            CatAppearance::Apricot => Some(r##"<defs><linearGradient id="coat" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#fff1de"/><stop offset="1" stop-color="#ffe7d2"/></linearGradient></defs><circle cx="30" cy="30" r="30" fill="url(#coat)"/>"##),
            _ => None,
        };
        if let Some(backdrop) = backdrop { let at=svg.find('>').unwrap()+1; svg.insert_str(at,backdrop); }
        svg
    }
}

fn paint_coat_background(pixels:&mut Pixmap,frame:SurfaceFrame,appearance:CatAppearance,scale:f32) {
    let stops=match appearance {
        CatAppearance::AmeowBlue => vec![tiny_skia::GradientStop::new(0.,tiny_skia::Color::from_rgba8(0,141,255,255)),tiny_skia::GradientStop::new(0.58,tiny_skia::Color::from_rgba8(0,83,182,255)),tiny_skia::GradientStop::new(1.,tiny_skia::Color::from_rgba8(0,52,119,255))],
        CatAppearance::Apricot => vec![tiny_skia::GradientStop::new(0.,tiny_skia::Color::from_rgba8(255,241,222,255)),tiny_skia::GradientStop::new(1.,tiny_skia::Color::from_rgba8(255,231,210,255))],
        _=>return,
    };
    if frame.surface>60. {return;}
    let origin=(frame.native-frame.surface)*0.5;
    let shader=tiny_skia::LinearGradient::new(tiny_skia::Point::from_xy(origin,origin),tiny_skia::Point::from_xy(origin+frame.surface,origin+frame.surface),stops,tiny_skia::SpreadMode::Pad,Transform::identity()).expect("coat gradient");
    let paint=tiny_skia::Paint{shader,..Default::default()};
    pixels.fill_path(&rounded_path(origin,frame.surface,frame.radius),&paint,tiny_skia::FillRule::Winding,Transform::from_scale(scale,scale),None);
}

// SVG output is straight BGRA; tiny-skia input is premultiplied RGBA. Convert
// only when preparing a new local pose, never once per window geometry frame.
pub(crate) fn prepared_pixels(source: &RenderImage) -> Pixmap {
    let side = source.size(0).width.0 as u32;
    // Two transparent source pixels keep Bilinear sampling away from Pad edges.
    let mut pixels = Pixmap::new(side + 4, side + 4).expect("prepared source size");
    let width = pixels.width() as usize;
    for (i, source) in source.as_bytes(0).expect("Mascot pixels").chunks_exact(4).enumerate() {
        let offset = ((i / side as usize + 2) * width + i % side as usize + 2) * 4;
        let pixel = &mut pixels.data_mut()[offset..offset+4];
        let a = source[3] as u16;
        for (c, channel) in pixel[..3].iter_mut().zip([source[2], source[1], source[0]]) { *c = ((channel as u16 * a + 127) / 255) as u8; }
        pixel[3] = source[3];
    }
    pixels
}
pub(crate) fn straight_bgra(pixels: Pixmap) -> Vec<u8> {
    let mut bytes = pixels.take();
    for p in bytes.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a == 0 { p.fill(0); continue; }
        p.swap(0, 2);
        if a != 255 { for c in &mut p[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8; } }
    }
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceFrame {
    pub native: f32,
    pub surface: f32,
    pub radius: f32,
}
impl SurfaceFrame {
    pub fn new(g: Geometry) -> Self { Self { native: g.native, surface: g.surface, radius: g.radius.min(g.surface * 0.5) } }
    pub fn side(self, scale: f32) -> f32 { (self.native * scale).ceil() / scale }
    pub fn bounds(self, carrier: Bounds<Pixels>) -> Bounds<Pixels> {
        let origin = px((self.native - self.surface) * 0.5);
        Bounds::new(carrier.origin + point(origin, origin), size(px(self.surface), px(self.surface)))
    }
    pub(crate) fn compose(self, art: Option<&Pixmap>, alpha: f32, night: bool, scale: f32) -> Pixmap {
        self.compose_offset(art, alpha, night, scale, 0., 1.)
    }
    fn compose_offset(self, art: Option<&Pixmap>, alpha: f32, night: bool, scale: f32, offset_y: f32, art_scale: f32) -> Pixmap {
        let mut pixels = self.background(night, scale);
        if let Some(art) = art.filter(|_| alpha > 0.) {
            let side = self.surface * art_scale;
            let factor = side * scale / (art.width() - 4) as f32;
            let origin = (self.native - side) * 0.5;
            let offset = origin * scale - 2. * factor;
            pixels.draw_pixmap(0, 0, art.as_ref(), &tiny_skia::PixmapPaint { opacity: alpha, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, Transform::from_row(factor, 0., 0., factor, offset, offset + offset_y * scale), None);
        }
        self.apply_mask(&mut pixels, scale);
        pixels
    }
    pub(crate) fn background(self, night: bool, scale: f32) -> Pixmap {
        let side = (self.side(scale) * scale).round() as u32;
        let mut pixels = Pixmap::new(side, side).expect("surface size");
        let palette = Palette::new(night);
        let color = |c: Hsla| { let c: Rgba = c.into(); tiny_skia::Color::from_rgba(c.r, c.g, c.b, c.a).expect("surface color") };
        let border = if night { palette.surface.blend(gpui::white().opacity(0.15)) } else { palette.border };
        // Composite before the common outer AA mask, including the border.
        pixels.fill(color(border));
        let origin = (self.native - self.surface) * 0.5;
        let border_width = (scale.abs() - 0.5).ceil() / scale;
        let inner = rounded_path(origin + border_width, self.surface - 2. * border_width, (self.radius - border_width).max(0.));
        let paint = tiny_skia::Paint { shader: tiny_skia::Shader::SolidColor(color(palette.surface)), ..Default::default() };
        pixels.fill_path(&inner, &paint, tiny_skia::FillRule::Winding, Transform::from_scale(scale, scale), None);
        pixels
    }
    pub(crate) fn apply_mask(self, pixels: &mut Pixmap, scale: f32) {
        let origin = (self.native - self.surface) * 0.5;
        let mut mask = tiny_skia::Mask::new(pixels.width(), pixels.height()).expect("surface mask");
        mask.fill_path(&rounded_path(origin, self.surface, self.radius), tiny_skia::FillRule::Winding, true, Transform::from_scale(scale, scale));
        pixels.apply_mask(&mask);
    }
}
fn rounded_path(origin: f32, side: f32, radius: f32) -> tiny_skia::Path {
    let (l, r) = (origin, origin + side);
    let a = radius.min(side * 0.5);
    let k = a * 0.5522848;
    let mut p = tiny_skia::PathBuilder::new();
    p.move_to(l + a, l); p.line_to(r - a, l);
    p.cubic_to(r - a + k, l, r, l + a - k, r, l + a); p.line_to(r, r - a);
    p.cubic_to(r, r - a + k, r - a + k, r, r - a, r); p.line_to(l + a, r);
    p.cubic_to(l + a - k, r, l, r - a + k, l, r - a); p.line_to(l, l + a);
    p.cubic_to(l, l + a - k, l + a - k, l, l + a, l); p.close();
    p.finish().expect("rounded surface")
}

pub(crate) fn crayon_pixels(choice: CatAppearance, night: bool) -> image::RgbaImage {
    let portrait = |bytes: &[u8]| {
        let art = image::load_from_memory(bytes).expect("embedded portrait").into_rgba8();
        if night && choice.dark_coat() { dark_coat_outline(&art) } else { art }
    };
    let i = match choice {
        CatAppearance::Milk => 0,
        CatAppearance::Ginger => 1,
        CatAppearance::Huajuan => return portrait(include_bytes!("../assets/cat-appearance/huajuan-art.png")),
        CatAppearance::Waipi => return portrait(include_bytes!("../assets/cat-appearance/waipi-art.png")),
        CatAppearance::Jojo => return portrait(include_bytes!("../assets/cat-appearance/jojo-art.png")),
        CatAppearance::Huoguo => return portrait(include_bytes!("../assets/cat-appearance/huoguo-art.png")),
        _ => 2,
    };
    let heads: [&[u8]; 3] = [
        include_bytes!("../assets/full-corner/head0.png"),
        include_bytes!("../assets/full-corner/head1.png"),
        include_bytes!("../assets/full-corner/head2.png"),
    ];
    let eyes: [&[u8]; 3] = [
        include_bytes!("../assets/full-corner/gaze0.png"),
        include_bytes!("../assets/full-corner/gaze1.png"),
        include_bytes!("../assets/full-corner/gaze2.png"),
    ];
    let mut head = image::load_from_memory_with_format(heads[i], image::ImageFormat::Png)
        .expect("embedded crayon")
        .into_rgba8();
    if night && i == 2 {
        head = dark_coat_outline(&head);
    }
    let eyes = image::load_from_memory_with_format(eyes[i], image::ImageFormat::Png)
        .expect("embedded eyes")
        .into_rgba8();
    image::imageops::overlay(&mut head, &eyes, 0, 0);
    head
}

pub(crate) fn dark_coat_outline(head: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = head.dimensions();
    let radius = (width * 8 + 150) / 300;
    let mut horizontal = vec![0_u8; (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            horizontal[(y * width + x) as usize] = (x.saturating_sub(radius)
                ..=(x + radius).min(width - 1))
                .map(|sx| head.get_pixel(sx, y)[3])
                .max()
                .unwrap_or(0);
        }
    }
    image::RgbaImage::from_fn(width, height, |x, y| {
        let alpha = (y.saturating_sub(radius)..=(y + radius).min(height - 1))
            .map(|sy| horizontal[(sy * width + x) as usize])
            .max()
            .unwrap_or(0) as f32
            / 255.;
        let source = head.get_pixel(x, y);
        let ink = source[3] as f32 / 255.;
        let under = alpha * (1. - ink);
        let out = ink + under;
        if out == 0. {
            return image::Rgba([0; 4]);
        }
        let mut p = [0; 4];
        for c in 0..3 {
            p[c] = ((source[c] as f32 * ink + [216., 219., 227.][c] * under) / out).round() as u8;
        }
        p[3] = (out * 255.).round() as u8;
        image::Rgba(p)
    })
}

#[cfg(test)]
fn rig(p: Pose, night: bool) -> String {
    crate::mascot_layers::rig_source(crate::mascot_layers::classic_source(CatAppearance::Classic, night, false), p, night)
}

pub fn preview_pose(state: &str) -> Option<Pose> {
    use crate::mascot_motion::{Action, action_pose};
    let (name, timestamp) = state.split_once('@').map_or((state, None), |(name,time)| (name,time.parse::<u64>().ok()));
    let (action, peak) = match name {
        "mascot-blink" => (Action::Blink,130), "mascot-observe" => (Action::Observe,1300), "mascot-ears" => (Action::Ears,120),
        "mascot-drowsy" => (Action::Drowsy,2710), "mascot-knead" => (Action::Knead,1020), "mascot-hide" => (Action::Hide,1200),
        "mascot-slow-blink" => (Action::SlowBlink,1200), "mascot-pass" => (Action::Pass,112), "mascot-welcome" => (Action::Welcome,550),
        _ => return None,
    };
    Some(action_pose(action,timestamp.unwrap_or(peak),1.))
}

#[cfg(test)]
mod tests {
    use super::{prepared_pixels, straight_bgra, rig, Pose, SurfaceFrame};
    use crate::model::Geometry;
    use gpui::{point, px, Bounds, DevicePixels, RenderImage, size, SvgRenderer, SvgSize};
    use std::sync::Arc;

    const CALLBACKS: &[u64] = &[
            0, 18, 22, 25, 28, 31, 35, 39, 42, 45, 48, 52, 56, 59, 62, 65,
            69, 72, 75, 78, 81, 84, 87, 90, 93, 97, 100, 103, 106, 109, 112, 115,
            119, 122, 125, 129, 132, 135, 139, 142, 145, 148, 152, 156, 159, 162, 165, 169,
            173, 176, 179, 181, 185, 189, 191, 194, 197, 199, 204, 208, 211, 213, 216, 220,
            223, 234, 239, 242, 251, 256, 268, 272, 285, 289, 301, 318, 334, 351, 367, 384,
            400, 418, 434, 452, 467, 484, 501, 517, 534, 550, 568, 584, 601, 617, 634, 650,
            668, 684, 701, 717, 734, 750, 767, 784
    ];

    fn snap(value: f32) -> f32 { (value.abs() - 0.5).ceil().copysign(value) }
    fn alpha_center(bytes: &[u8], side: usize) -> ([f64; 2], u64) {
        let mut moment = [0., 0.];
        let mut area = 0u64;
        for (i, pixel) in bytes.chunks_exact(4).enumerate() {
            let a = pixel[3] as u64;
            area += a;
            moment[0] += (i % side) as f64 * a as f64 + 0.5 * a as f64;
            moment[1] += (i / side) as f64 * a as f64 + 0.5 * a as f64;
        }
        (moment.map(|v| v / area as f64), area)
    }
    fn prepared(renderer: &SvgRenderer, night: bool, scale: f32) -> tiny_skia::Pixmap {
        prepared_pixels(&renderer.render_single_frame(rig(Pose::default(), night).as_bytes(), scale).unwrap())
    }
    fn assert_carrier(frame: SurfaceFrame, scale: f32) {
        let side = frame.side(scale) * scale;
        // GPUI style first rounds size, then paint_image rounds near/far. The
        // carrier is already integral; full source bounds==image_bounds, with
        // no dynamic quad bounds or cropped atlas rectangle to snap separately.
        assert!((side - snap(side)).abs() < 0.0001);
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(frame.side(scale)), px(frame.side(scale))));
        assert!((f32::from(frame.bounds(bounds).center().x) - frame.native * 0.5).abs() < 0.0001);
    }

    #[test]
    fn composed_pixels_keep_whole_circle_screen_anchor_on_recorded_collapse() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut times = Vec::new();
        let mut maximum_center_error = 0f64;
        for scale in [1., 1.25, 1.5, 2.] {
            let art = prepared(&renderer, false, scale); // Once per pose, not per diameter.
            let mut motion = crate::repair_motion::Motion::new(0);
            motion.tick(0, true, true);
            motion.tick(0, false, false);
            let mut negative = 0;
            for &now in CALLBACKS {
                motion.tick(now, false, false);
                if motion.x >= 0. { continue; }
                let frame = SurfaceFrame::new(motion.geometry());
                assert!(frame.surface * scale / ((art.width() - 4) as f32) < 0.75, "actual source scale must use Bilinear, not identity/translation Nearest");
                assert_carrier(frame, scale);
                let start = std::time::Instant::now();
                let pixels = frame.compose(Some(&art), 1., false, scale);
                let side = pixels.width() as usize;
                let bytes = straight_bgra(pixels);
                times.push(start.elapsed().as_micros());
                let (center, _) = alpha_center(&bytes, side);
                for (c, origin) in center.into_iter().zip([504., 304.]) {
                    let screen = origin + c / scale as f64;
                    let expected = origin + 40.;
                    maximum_center_error = maximum_center_error.max((screen - expected).abs() * scale as f64);
                    assert!((screen - expected).abs() < 0.025 / scale as f64, "{now}ms @{scale}: {screen}");
                }
                negative += 1;
            }
            assert!(negative > 10);
        }
        for (surface, old_center) in [(59.32672, 39.5), (58.687088, 40.5), (59., 39.5)] {
            // Includes the half-pixel tie which a raw float quad still snaps wrong.
            assert_eq!(snap((80. - surface) * 0.5) + snap(surface) * 0.5, old_center);
            let frame = SurfaceFrame::new(Geometry { surface, ..Geometry::at(0.) });
            let pixels = frame.compose(None, 0., false, 1.);
            assert!((alpha_center(&straight_bgra(pixels), 80).0[0] - 40.).abs() < 0.025);
        }
        times.sort();
        eprintln!("whole-circle maximum coverage-center error={maximum_center_error:.6} device px");
        eprintln!("cached-source composition ({} samples): median={}us p95={}us max={}us", times.len(), times[times.len()/2], times[times.len()*95/100], times[times.len()-1]);
    }

    #[test]
    fn final_paint_keeps_subpixel_radius_and_zero_endpoint_phase() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for scale in [1., 1.25, 1.5, 2.] {
            let art = prepared(&renderer, true, scale);
            let mut previous = None;
            let mut previous_area = 0;
            for surface in [58.75, 59., 59.25, 59.5, 59.75, 60.] {
                let frame = SurfaceFrame::new(Geometry { surface, ..Geometry::at(0.) });
                let pixels = frame.compose(Some(&art), 1., true, scale);
                let side = pixels.width() as usize;
                let bytes = straight_bgra(pixels);
                let (center, area) = alpha_center(&bytes, side);
                assert!(center.into_iter().all(|c| (c - 40. * scale as f64).abs() < 0.025));
                assert!(area > previous_area, "radius must not stick at 2dp intervals");
                if let Some(previous) = previous { assert_ne!(bytes, previous); }
                previous = Some(bytes);
                previous_area = area;
            }
            let mut last_center: Option<f64> = None;
            for x in [-0.00001, 0., 0.00001] {
                let mut g = Geometry::at(x);
                g.surface += 140. * x.min(0.);
                let frame = SurfaceFrame::new(g);
                assert_carrier(frame, scale);
                let pixels = frame.compose(None, 0., false, scale);
                let side = pixels.width() as usize;
                let center = alpha_center(&straight_bgra(pixels), side).0;
                if let Some(last) = last_center { assert!((center[0] - last).abs() < 0.025); }
                last_center = Some(center[0]);
            }
            for x in [0., 1.] {
                let frame = SurfaceFrame::new(Geometry::at(x));
                assert_carrier(frame, scale);
                let pixels = frame.compose(None, 0., false, scale);
                let side = pixels.width() as usize;
                let center = alpha_center(&straight_bgra(pixels), side).0;
                assert!((center[0] - frame.native as f64 * scale as f64 * 0.5).abs() < 0.025);
            }
        }
    }

    #[test]
    fn cached_art_landmarks_follow_the_same_continuous_surface_transform() {
        let mut maximum_sampling_error = 0f64;
        for scale in [1., 1.25, 1.5, 2.] {
            let source_side = (120. * scale) as u32; // Same 2x preparation as the real rig.
            let mut art = tiny_skia::Pixmap::new(source_side + 4, source_side + 4).unwrap();
            for (y, color) in [(30., tiny_skia::Color::from_rgba8(255, 0, 0, 255)), (45., tiny_skia::Color::from_rgba8(0, 255, 0, 255))] {
                let mut path = tiny_skia::PathBuilder::new();
                path.push_circle(2. + 60. * scale, 2. + y * 2. * scale, 3.);
                let paint = tiny_skia::Paint { shader: tiny_skia::Shader::SolidColor(color), ..Default::default() };
                art.fill_path(&path.finish().unwrap(), &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
            }
            for surface in [57., 58.687088, 59., 59.32672, 60., 70.] {
                let frame = SurfaceFrame::new(Geometry { surface, ..Geometry::at(0.) });
                let pixels = frame.compose(Some(&art), 1., false, scale);
                let side = pixels.width() as usize;
                let bytes = straight_bgra(pixels);
                for (channel, source_y) in [(2, 30.), (1, 45.)] {
                    let mut mass = 0.;
                    let mut moment = [0., 0.];
                    for (i, p) in bytes.chunks_exact(4).enumerate() {
                        let weight = p[channel].saturating_sub(p[0]) as f64;
                        mass += weight;
                        moment[0] += (i % side) as f64 * weight + 0.5 * weight;
                        moment[1] += (i / side) as f64 * weight + 0.5 * weight;
                    }
                    let expected = [40. * scale, (40. + surface * (source_y / 60. - 0.5)) * scale];
                    for (axis, (actual, expected)) in moment.map(|v| v / mass).into_iter().zip(expected).enumerate() {
                        let error = (actual - expected as f64).abs();
                        maximum_sampling_error = maximum_sampling_error.max(error);
                        // Center registration is symmetric. A small off-center
                        // feature has normal discrete Bilinear coverage error.
                        let tolerance = if axis == 0 || source_y == 30. { 0.025 } else { 0.2 };
                        assert!(error < tolerance, "@{scale} S{surface} marker{source_y}: {actual} vs {expected}");
                    }
                }
            }
        }
        eprintln!("cached landmark maximum coverage-centroid error={maximum_sampling_error:.6} device px");
    }

    #[test]
    fn composed_frame_preserves_reversal_reduced_and_legitimate_travel() {
        for scale in [1., 1.25, 1.5, 2.] {
            for x in [0., 0.2, 0.9, 1.] {
                let g = Geometry::at(x);
                let frame = SurfaceFrame::new(g);
                let hover = [snap(2.3 * scale) / scale, snap(-1.7 * scale) / scale];
                let carrier = Bounds::new(point(px(hover[0]), px(hover[1])), size(px(frame.side(scale)), px(frame.side(scale))));
                let bounds = frame.bounds(carrier);
                assert!((f32::from(bounds.origin.x) - (hover[0] + g.gutter)).abs() < 0.0001);
                assert!((f32::from(bounds.center().x) - (hover[0] + g.native * 0.5)).abs() < 0.0001);
            }
            let mut motion = crate::repair_motion::Motion::new(0);
            motion.tick(0, true, true);
            motion.tick(0, false, false);
            for &now in CALLBACKS.iter().filter(|&&now| now <= 452) { motion.tick(now, false, false); }
            assert!(motion.x < 0.);
            let before = SurfaceFrame::new(motion.geometry());
            motion.tick(452, true, false);
            assert_eq!(SurfaceFrame::new(motion.geometry()), before);
            for target in [true, false] {
                motion.tick(551, target, true);
                let frame = SurfaceFrame::new(motion.geometry());
                let expected = Geometry::at(if target { 1. } else { 0. });
                assert_eq!(frame, SurfaceFrame::new(expected));
                assert_carrier(frame, scale);
            }
        }
    }

    #[test]
    fn prepared_source_is_premultiplied_padded_and_roundtrips_bgra() {
        let source = RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(1, 1, vec![0, 0, 255, 128]).unwrap())]);
        let pixels = prepared_pixels(&source);
        assert_eq!(&pixels.data()[(2*5+2)*4..(2*5+3)*4], &[128, 0, 0, 128]);
        assert_eq!(&pixels.data()[..4], &[0, 0, 0, 0]);
        let bytes = straight_bgra(pixels);
        assert_eq!(&bytes[(2*5+2)*4..(2*5+3)*4], &[0, 0, 255, 128]);
        assert_eq!(&bytes[..4], &[0, 0, 0, 0]);
        let red = [0, 0, 255, 128].repeat(100);
        let source = RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(10, 10, red).unwrap())]);
        let art = prepared_pixels(&source);
        let frame = SurfaceFrame::new(Geometry::at(0.));
        let bytes = straight_bgra(frame.compose(Some(&art), 1., false, 1.));
        let center = &bytes[(40*80+40)*4..(40*80+41)*4];
        for (&actual, expected) in center.iter().zip([127u8, 127, 255, 255]) {
            assert!(actual.abs_diff(expected) <= 1, "straight/premultiplied alpha must composite once over the white surface");
        }
    }

    #[test]
    fn native_rig_preserves_foreground_and_closes_both_eyes_without_glints() {
        for night in [false, true] {
            let rest = rig(Pose::default(), night);
            let closed = rig(Pose { blink: 1., gaze: [0.6, -0.12], head: [0.3, -0.06], head_tilt: 0.075, ears: [0.14, -0.045], ..Pose::default() }, night);
            for side in ["left", "right"] {
                assert!(closed.contains(&format!("id=\"glint-{side}\" opacity=\"0\"")));
            }
            let renderer = SvgRenderer::new(Arc::new(()));
            for scale in [1, 2] {
                let width = 60 * scale;
                let render = |svg: &str| {
                    let parsed = renderer.parse_svg(svg.as_bytes()).unwrap();
                    renderer.render_parsed(&parsed, SvgSize::ExactSize(size(DevicePixels(width), DevicePixels(width)))).unwrap()
                };
                let open_image = render(&rest);
                let closed_image = render(&closed);
                let open = open_image.as_bytes(0).unwrap();
                let shut = closed_image.as_bytes(0).unwrap();
                assert_ne!(open, shut, "eyes must visibly change");
                let foreground = (42 * scale * width * 4) as usize;
                // Rotated SVG group bounds can round Night's gradient red channel by 2/255.
                // Keep exact coverage and the unchanged foreground source, including transforms.
                for (a, b) in open[foreground..].chunks_exact(4).zip(shut[foreground..].chunks_exact(4)) {
                    assert_eq!(a[3], b[3], "foreground coverage must stay fixed");
                    assert!(a[..3].iter().zip(&b[..3]).all(|(a,b)| a.abs_diff(*b) <= 2), "foreground color changed beyond raster rounding");
                }
                assert_eq!(shut[3], 0, "circular clip excludes the corner");
                if let Some(directory) = std::env::var_os("AMEOW_MASCOT_RASTER_DIR") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    for (name, bytes) in [("open", open), ("closed", shut)] {
                        std::fs::write(directory.join(format!("{}-{name}-{width}.bgra", if night { "night" } else { "light" })), bytes).unwrap();
                    }
                }
            }
            let resting_parts = crate::mascot_layers::Parts::new(&rest);
            let closed_parts = crate::mascot_layers::Parts::new(&closed);
            assert_eq!(resting_parts.perch, closed_parts.perch);
            assert_eq!(resting_parts.paws, closed_parts.paws);
            assert!(closed.contains("rx=\"30\""));
        }
    }

    #[test]
    fn approved_action_keyframes_use_the_native_svg_renderer() {
        use crate::mascot_motion::{Action, action_pose};
        use ameow_next::cat_appearance::CatAppearance;
        let renderer=SvgRenderer::new(Arc::new(()));
        for choice in [CatAppearance::Classic,CatAppearance::AmeowBlue,CatAppearance::Apricot] {
            for night in [false,true] {
                for action in [Action::Drowsy,Action::Knead,Action::Hide,Action::SlowBlink,Action::Pass,Action::Welcome] {
                    for t in [0,action.duration()/4,action.duration()/2,action.duration()*3/4,action.duration()] {
                        let svg=crate::mascot_layers::rig_source(crate::mascot_layers::classic_source(choice,night,false),action_pose(action,t,1.),night||choice!=CatAppearance::Classic);
                        let image=renderer.render_single_frame(svg.as_bytes(),1.).expect("approved action must render");
                        assert!(image.as_bytes(0).unwrap().chunks_exact(4).any(|p|p[3]!=0));
                        if let Some(directory)=std::env::var_os("AMEOW_MASCOT_RASTER_DIR") {
                            let directory=std::path::PathBuf::from(directory);
                            std::fs::create_dir_all(&directory).unwrap();
                            let mut bytes=image.as_bytes(0).unwrap().to_vec();
                            for pixel in bytes.chunks_exact_mut(4) {pixel.swap(0,2);}
                            let size=image.size(0);
                            image::save_buffer(directory.join(format!("{choice:?}-{night}-{action:?}-{t}.png")),&bytes,size.width.0 as u32,size.height.0 as u32,image::ColorType::Rgba8).unwrap();
                        }
                    }
                }
            }
        }
    }
}
