//! Static settings previews at the painted device size.
use ameow_next::cat_appearance::CatAppearance;
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};

pub fn element(choice: CatAppearance, night: bool, logical_size: f32) -> AnyElement {
    if crate::mascot_layers::is_crayon(choice) {
        static PREVIEWS: [OnceLock<Arc<RenderImage>>; CatAppearance::ALL.len() * 2] =
            [const { OnceLock::new() }; CatAppearance::ALL.len() * 2];
        let outline = night && matches!(choice, CatAppearance::Soot | CatAppearance::Huajuan | CatAppearance::Waipi);
        let image = PREVIEWS[choice.index() * 2 + usize::from(outline)].get_or_init(|| {
            let mut pixels = image::load_from_memory(choice.preview_png(false))
                .expect("embedded cat preview").into_rgba8();
            if outline { pixels = crate::mascot::dark_coat_outline(&pixels); }
            for pixel in pixels.pixels_mut() { pixel.0.swap(0, 2); }
            Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
        });
        return img(image.clone()).size(px(logical_size)).into_any_element();
    }
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let scale = window.scale_factor();
            let side = (logical_size * scale).round().max(1.) as u32;
            // GPUI retires keys missing from the next frame. Keep the two coats together.
            let state = window.use_keyed_state(
                ("cat-preview", choice.index()),
                cx,
                |_, _| [None::<(u32, Arc<RenderImage>)>, None],
            );
            let image = state.update(cx, |coats, cx| {
                let cache = &mut coats[usize::from(night && choice == CatAppearance::Classic)];
                if !cache.as_ref().is_some_and(|(s, _)| *s == side) {
                    let image = classic_preview(&cx.svg_renderer(), choice, night, side);
                    if let Some((_, old)) = cache.replace((side, image)) {
                        let _ = window.drop_image(old);
                    }
                }
                cache.as_ref().unwrap().1.clone()
            });
            let destination = Bounds::new(
                window.pixel_snap_point(bounds.origin),
                size(px(side as f32 / scale), px(side as f32 / scale)),
            );
            let _ = window.paint_image(
                destination,
                destination,
                Corners::default(),
                image,
                0,
                false,
            );
        },
    )
    .size(px(logical_size))
    .into_any_element()
}

fn classic_preview(
    renderer: &SvgRenderer,
    choice: CatAppearance,
    night: bool,
    side: u32,
) -> Arc<RenderImage> {
    // The static Compact SVG includes the clipped sill and paws. Its circular
    // window background is painted separately by Compact and stays absent here.
    let source = crate::mascot_layers::classic_source(choice, night, false);
    crate::cat_raster::svg(renderer, source, side)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn classic_previews_preserve_transparency_coat_and_sill_at_device_sizes() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for (cat, night) in [
            (CatAppearance::Classic, false),
            (CatAppearance::Classic, true),
            (CatAppearance::AmeowBlue, false),
            (CatAppearance::Apricot, false),
        ] {
            for side in [24, 30, 36, 48] {
                let image = classic_preview(&renderer, cat, night, side);
                let pixels = image.as_bytes(0).unwrap();
                let n = side as usize;
                assert_eq!(pixels.len(), n * n * 4);
                let pixel = |x: usize, y: usize| {
                    let offset = (y * n + x) * 4;
                    &pixels[offset..offset + 4]
                };
                assert_eq!(pixel(n / 2, n / 6)[3], 0);
                assert_eq!(pixel(0, n - 1)[3], 0);
                let coat = pixel(n / 2, n / 2);
                assert_eq!(coat[3], 255);
                if cat == CatAppearance::Classic {
                    assert_eq!(coat[1] > 128, night);
                }
                // The bottom of the sill should continue its gradient without
                // a contrasting last row from the old 60px PNG export.
                let bottom = pixel(n / 2, n - 1);
                let above = pixel(n / 2, n - 2);
                assert!(bottom[3] > 220);
                assert!((0..3).all(|c| bottom[c].abs_diff(above[c]) < 20));
            }
        }
    }
}
