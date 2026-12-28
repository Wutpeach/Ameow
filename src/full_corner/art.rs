use super::{CAT_SIZE, CatPose};
use ameow_next::{cat_appearance::CatAppearance, desktop_preferences::Tool};
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};
use std::{cell::RefCell, rc::Rc};

struct ClassicImage {
    choice: CatAppearance,
    pose: CatPose,
    night: bool,
    side: u32,
    image: Arc<RenderImage>,
}

#[derive(Default)]
pub struct CatArt {
    cache: Option<(CatAppearance, CatPose, bool, Arc<RenderImage>)>,
    classic: Rc<RefCell<Option<ClassicImage>>>,
}
impl CatArt {
    pub fn element(&mut self, choice: CatAppearance, pose: CatPose, night: bool) -> AnyElement {
        let crayon = crate::mascot_layers::is_crayon(choice);
        if !crayon {
            return self.classic_element(choice, pose, night);
        }
        let cache_pose = CatPose::default();
        let mut retired = None;
        if !self
            .cache
            .as_ref()
            .is_some_and(|(c, p, n, _)| *c == choice && *p == cache_pose && *n == night)
        {
            let image = render_image(crate::mascot::crayon_pixels(choice, night));
            retired = self
                .cache
                .replace((choice, cache_pose, night, image))
                .map(|(_, _, _, image)| image);
        }
        let image = self.cache.as_ref().unwrap().3.clone();
        let entry = entry_transform(pose.entry_progress, crayon);
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if let Some(old) = &retired {
                    let _ = window.drop_image(old.clone());
                }
                let width = bounds.size.width * entry[0];
                let height = bounds.size.height * entry[1];
                let destination = Bounds::new(
                    bounds.origin
                        + point(
                            (bounds.size.width - width) * 0.5,
                            (bounds.size.height - height) * 0.5 + px(entry[2]),
                        ),
                    size(width, height),
                );
                if entry[3] > 0. {
                    let _ = window.paint_image(
                        destination,
                        destination,
                        Corners::default(),
                        image.clone(),
                        0,
                        false,
                    );
                }
            },
        )
        .size(px(CAT_SIZE))
        .opacity(entry[3])
        .into_any_element()
    }

    fn classic_element(&self, choice: CatAppearance, pose: CatPose, night: bool) -> AnyElement {
        let cache = self.classic.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if pose.entry_progress <= 0. {
                    return;
                }
                let scale = window.scale_factor();
                let side = (f32::from(bounds.size.width) * scale).round().max(1.) as u32;
                let mut cache = cache.borrow_mut();
                if !cache.as_ref().is_some_and(|c| {
                    c.choice == choice && c.pose == pose && c.night == night && c.side == side
                }) {
                    // Nest the original 52x29 viewport inside the 28px carrier.
                    // Its crop, aspect ratio and animated lower clip stay intact.
                    let rig = classic_rig(choice, pose, night);
                    let nested = rig.replacen("<svg ", "<svg x=\"0\" y=\"11.5\" ", 1);
                    let source = format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="52" height="52" viewBox="0 0 52 52">{nested}</svg>"#
                    );
                    let image = crate::cat_raster::svg(&cx.svg_renderer(), &source, side);
                    let previous = cache.replace(ClassicImage { choice, pose, night, side, image });
                    if let Some(previous) = previous {
                        let _ = window.drop_image(previous.image);
                    }
                }
                let destination = Bounds::new(
                    window.pixel_snap_point(bounds.origin),
                    size(px(side as f32 / scale), px(side as f32 / scale)),
                );
                let _ = window.paint_image(
                    destination, destination, Corners::default(), cache.as_ref().unwrap().image.clone(), 0, false,
                );
            },
        )
        .size(px(CAT_SIZE))
        .into_any_element()
    }
}

fn classic_rig(choice: CatAppearance, pose: CatPose, night: bool) -> String {
    let u = pose.entry_progress.clamp(0., 1.) * 438.;
    let head_y = if u < 332. {
        25. - 26.15 * ease((u - 110.) / 222.)
    } else {
        -1.15 * (1. - smooth((u - 332.) / 106.))
    };
    let p = crate::mascot_motion::Pose {
        gaze: pose.gaze.map(|v| v * 0.85),
        head: [
            pose.gaze[0] * 1.2,
            pose.gaze[1] * 0.58 - 1.65 * pose.nod + head_y,
        ],
        head_tilt: (pose.gaze[0] * 6. - 2. * pose.nod).to_radians(),
        blink: pose.blink,
        ears: if pose.right_ear {
            [0., -0.2 * pose.ear]
        } else {
            [0.2 * pose.ear, 0.]
        },
        ..Default::default()
    };
    let mut svg = crate::mascot_layers::rig_source(
        crate::mascot_layers::classic_source(choice, night, true),
        p,
        night || choice != CatAppearance::Classic,
    );
    for (i, delay) in [18., 47.].into_iter().enumerate() {
        let v = u - delay;
        let y = 8.6 * (1. - ease(v / 99.))
            + 0.5 * (smooth((v - 90.) / 29.) - smooth((v - 119.) / 106.));
        // rig_source owns the paw transform. Wrap it so the entry retains its own clock.
        let start = svg
            .find(&format!("<g id=\"paw{i}\""))
            .expect("approved paw");
        let end = crate::mascot_layers::group_end(&svg, start);
        svg.insert_str(end, "</g>");
        svg.insert_str(
            start,
            &format!(
                "<g opacity=\"{}\" transform=\"translate(0 {y})\">",
                smooth(v / 28.)
            ),
        );
    }
    svg = svg.replace(
        "id=\"head\" transform=",
        &format!(
            "id=\"head\" opacity=\"{}\" transform=",
            smooth((u - 110.) / 38.)
        ),
    );
    svg
}

pub fn entry_transform(progress: f32, crayon: bool) -> [f32; 4] {
    let k = progress.clamp(0., 1.);
    if !crayon {
        return [1., 1., 0., if k > 0. { 1. } else { 0. }];
    }
    let first = 1. - (1. - (k / 0.49).clamp(0., 1.)).powf(2.65);
    let settle = smooth((k - 0.49) / 0.27);
    let home = smooth((k - 0.76) / 0.24);
    [
        0.56 + 0.51 * first - 0.085 * settle + 0.015 * home,
        0.31 + 0.82 * first - 0.18 * settle + 0.05 * home,
        5. - 6.25 * first + 1.5 * settle - 0.25 * home,
        smooth(k * 344. / 52.),
    ]
}
fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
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
            for p in chalk.pixels_mut() {
                p.0[..3].fill(255);
            }
            [render_image(ink), render_image(chalk)]
        })
    });
    let i = match tool {
        Tool::Screenshot => 0,
        Tool::Notes => 1,
        Tool::Recording => 2,
    };
    img(icons[i][usize::from(night)].clone())
        .size(px(size))
        .flex_none()
}
fn render_image(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for p in pixels.pixels_mut() {
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::{CatAppearance, CatPose, classic_rig, entry_transform};
    #[test]
    fn crayon_entry_is_one_whole_elastic_reveal_then_exactly_static() {
        assert!(entry_transform(0.4, true)[0] > 1.);
        for t in [1., 2., 10.] {
            let p = entry_transform(t, true);
            assert!(
                (p[0] - 1.).abs() < 0.00001 && (p[1] - 1.).abs() < 0.00001 && p[2].abs() < 0.00001
            );
        }
    }
    #[test]
    fn classic_repeek_stays_on_its_anchor_and_paws_lead_the_head() {
        for choice in [
            CatAppearance::Classic,
            CatAppearance::AmeowBlue,
            CatAppearance::Apricot,
        ] {
            let svg = classic_rig(
                choice,
                CatPose {
                    entry_progress: 0.2,
                    ..Default::default()
                },
                false,
            );
            assert!(svg.contains("id=\"head\" opacity=\"0\""));
            assert!(svg.contains("id=\"paw0\""));
            for t in [0., 0.25, 0.5, 1.] {
                let e = entry_transform(t, false);
                assert_eq!(&e[..3], &[1., 1., 0.]);
            }
        }
    }
}
