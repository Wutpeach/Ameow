//! Settings keep the approved PNG composition, prepared at the actual DPI.
use ameow_next::cat_appearance::CatAppearance;
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};

pub fn element(choice: CatAppearance, night: bool, logical_size: f32) -> AnyElement {
    if crate::mascot_layers::is_crayon(choice) {
        static CRAYONS: OnceLock<[Arc<Image>; 3]> = OnceLock::new();
        let images = CRAYONS.get_or_init(|| {
            [
                CatAppearance::Milk,
                CatAppearance::Ginger,
                CatAppearance::Soot,
            ]
            .map(|cat| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    cat.preview_png(false).to_vec(),
                ))
            })
        });
        return img(images[choice.index() - 3].clone())
            .size(px(logical_size))
            .into_any_element();
    }
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let scale = window.scale_factor();
            let side = (logical_size * scale).round().max(1.) as u32;
            let state = window.use_keyed_state(
                ("cat-preview", choice.index() * 2 + usize::from(night)),
                cx,
                |_, _| None::<(u32, Arc<RenderImage>)>,
            );
            let image = state.update(cx, |cache, _| {
                if !cache.as_ref().is_some_and(|(s, _)| *s == side) {
                    let pixels = source(choice, night);
                    let image = crate::cat_raster::png(pixels, side);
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

fn source(choice: CatAppearance, night: bool) -> &'static image::RgbaImage {
    static PIXELS: OnceLock<[image::RgbaImage; 4]> = OnceLock::new();
    let pixels = PIXELS.get_or_init(|| {
        [
            CatAppearance::Classic.preview_png(false),
            CatAppearance::Classic.preview_png(true),
            CatAppearance::AmeowBlue.preview_png(false),
            CatAppearance::Apricot.preview_png(false),
        ]
        .map(|bytes| {
            image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .expect("approved cat preview")
                .into_rgba8()
        })
    });
    &pixels[if choice == CatAppearance::Classic {
        usize::from(night)
    } else {
        choice.index() + 1
    }]
}
