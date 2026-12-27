use super::{CAT_SIZE, CatPose};
use ameow_next::desktop_preferences::{Cat, Tool};
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub struct CatArt;
impl CatArt {
    pub fn element(&self, cat: Cat, pose: CatPose, night: bool) -> impl IntoElement + use<> {
        draw_cat(cat, pose, night, CAT_SIZE)
    }
}

pub fn tool_element(tool: Tool, night: bool, size: f32) -> gpui::Img {
    static ICONS: OnceLock<[[Arc<RenderImage>; 2]; 3]> = OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        [
            include_bytes!("../../assets/full-corner/shot.png").as_slice(),
            include_bytes!("../../assets/full-corner/notes.png").as_slice(),
            include_bytes!("../../assets/full-corner/rec.png").as_slice(),
        ]
        .map(|bytes| {
            let ink = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .expect("embedded Full tool icon")
                .into_rgba8();
            let mut chalk = ink.clone();
            for pixel in chalk.pixels_mut() {
                pixel.0[..3].fill(255);
            }
            [render_image(ink), render_image(chalk)]
        })
    });
    let index = match tool {
        Tool::Screenshot => 0,
        Tool::Notes => 1,
        Tool::Recording => 2,
    };
    img(icons[index][usize::from(night)].clone())
        .size(px(size))
        .flex_none()
}

struct Layers {
    head: Arc<RenderImage>,
    gaze: Arc<RenderImage>,
    night_head: Arc<RenderImage>,
}

fn artwork() -> &'static [Layers; 3] {
    static ART: OnceLock<[Layers; 3]> = OnceLock::new();
    ART.get_or_init(|| {
        let heads: [&[u8]; 3] = [
            include_bytes!("../../assets/full-corner/head0.png"),
            include_bytes!("../../assets/full-corner/head1.png"),
            include_bytes!("../../assets/full-corner/head2.png"),
        ];
        let eyes: [&[u8]; 3] = [
            include_bytes!("../../assets/full-corner/gaze0.png"),
            include_bytes!("../../assets/full-corner/gaze1.png"),
            include_bytes!("../../assets/full-corner/gaze2.png"),
        ];
        std::array::from_fn(|index| {
            let head_pixels =
                image::load_from_memory_with_format(heads[index], image::ImageFormat::Png)
                    .expect("embedded corner head")
                    .into_rgba8();
            let outlined = (index == 2).then(|| render_image(soot_outline(&head_pixels)));
            let head = render_image(head_pixels);
            let night_head = outlined.unwrap_or_else(|| head.clone());
            Layers {
                head,
                gaze: render_image(
                    image::load_from_memory_with_format(eyes[index], image::ImageFormat::Png)
                        .expect("embedded corner gaze")
                        .into_rgba8(),
                ),
                night_head,
            }
        })
    })
}

fn render_image(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

fn soot_outline(head: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = head.dimensions();
    let radius = 8;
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
        let mut pixel = [0; 4];
        for channel in 0..3 {
            pixel[channel] = ((source[channel] as f32 * ink + [216., 219., 227.][channel] * under)
                / out)
                .round() as u8;
        }
        pixel[3] = (out * 255.).round() as u8;
        image::Rgba(pixel)
    })
}

/// Keep the larger artwork in the settings previews.
pub fn cat_element(cat: Cat, pose: CatPose, night: bool) -> impl IntoElement {
    draw_cat(cat, pose, night, 32.)
}

/// Cached source pixels stay in the atlas. Expressions move and crop image quads.
fn draw_cat(cat: Cat, pose: CatPose, night: bool, side: f32) -> impl IntoElement {
    let index = match cat {
        Cat::Milk => 0,
        Cat::Ginger => 1,
        Cat::Soot => 2,
    };
    let layers = &artwork()[index];
    let head = if night {
        layers.night_head.clone()
    } else {
        layers.head.clone()
    };
    let gaze = layers.gaze.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale_x = 1. + 0.037 * pose.attention;
            let scale_y = 1. + 0.048 * pose.attention;
            let angle = pose.gaze[0] * 0.104 - 0.035 * pose.nod;
            let transform = Rig {
                bounds,
                scale_x,
                scale_y,
                angle,
                x: pose.gaze[0] * 1.15,
                y: pose.gaze[1] * 0.95 - 3.15 * pose.attention - 1.65 * pose.nod,
            };
            if pose.ear > 0.005 || angle.abs() > 0.002 {
                for band in 0..34 {
                    let top = band as f32 * 3.;
                    let height = (100. - top).min(3.);
                    let lift = pose.ear * smooth((34. - top) / 21.);
                    let skew = 6. * lift;
                    if lift <= 0.005 {
                        paint_region(
                            window,
                            head.clone(),
                            [0., top, 100., height],
                            transform.region([0., top, 100., height]),
                        );
                        continue;
                    }
                    let split = if pose.right_ear { 60. } else { 40. };
                    let left = if pose.right_ear {
                        [0., top, split, height]
                    } else {
                        [-skew, top, split + skew, height]
                    };
                    let right = if pose.right_ear {
                        [split, top, 100. - split + skew, height]
                    } else {
                        [split, top, 100. - split, height]
                    };
                    paint_region(
                        window,
                        head.clone(),
                        [0., top, split, height],
                        transform.region(left),
                    );
                    paint_region(
                        window,
                        head.clone(),
                        [split, top, 100. - split, height],
                        transform.region(right),
                    );
                }
            } else {
                paint_region(
                    window,
                    head.clone(),
                    [0., 0., 100., 100.],
                    transform.region([0., 0., 100., 100.]),
                );
            }
            let anchor = [52.5, 49.5, 51.5][index];
            let eye_scale_x = 1. + 0.04 * pose.blink;
            let eye_scale_y = 1. - 0.83 * pose.blink;
            let eyes = [
                pose.gaze[0] * 2.5,
                anchor + pose.gaze[1] * 2.2 + 0.95 * pose.blink - anchor * eye_scale_y,
                100. * eye_scale_x,
                100. * eye_scale_y,
            ];
            if angle.abs() > 0.002 {
                for band in 0..34 {
                    let top = band as f32 * 3.;
                    let height = (100. - top).min(3.);
                    paint_region(
                        window,
                        gaze.clone(),
                        [0., top, 100., height],
                        transform.region([
                            eyes[0],
                            eyes[1] + top * eye_scale_y,
                            eyes[2],
                            height * eye_scale_y,
                        ]),
                    );
                }
            } else {
                paint_region(
                    window,
                    gaze.clone(),
                    [0., 0., 100., 100.],
                    transform.region(eyes),
                );
            }
        },
    )
    .size(px(side))
}

struct Rig {
    bounds: Bounds<Pixels>,
    scale_x: f32,
    scale_y: f32,
    angle: f32,
    x: f32,
    y: f32,
}
impl Rig {
    fn region(&self, region: [f32; 4]) -> Bounds<Pixels> {
        let [x, y, width, height] = region;
        let cx = (x + width * 0.5 - 50.) * self.scale_x;
        let cy = (y + height * 0.5 - 55.) * self.scale_y;
        let (sin, cos) = self.angle.sin_cos();
        let center = [
            50. + self.x + cx * cos - cy * sin,
            55. + self.y + cx * sin + cy * cos,
        ];
        let w = width * self.scale_x;
        let h = height * self.scale_y;
        Bounds::new(
            self.bounds.origin
                + point(
                    self.bounds.size.width * ((center[0] - w * 0.5) / 100.),
                    self.bounds.size.height * ((center[1] - h * 0.5) / 100.),
                ),
            size(
                self.bounds.size.width * (w / 100.),
                self.bounds.size.height * (h / 100.),
            ),
        )
    }
}

fn paint_region(
    window: &mut Window,
    image: Arc<RenderImage>,
    source: [f32; 4],
    destination: Bounds<Pixels>,
) {
    let [x, y, width, height] = source;
    let whole = size(
        destination.size.width * (100. / width),
        destination.size.height * (100. / height),
    );
    let image_bounds = Bounds::new(
        destination.origin - point(whole.width * (x / 100.), whole.height * (y / 100.)),
        whole,
    );
    let _ = window.paint_image(
        destination,
        image_bounds,
        Corners::default(),
        image,
        0,
        false,
    );
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
