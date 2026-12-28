//! Prepare small cat textures at their painted device size before atlas sampling.
use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize, size};
use image::{ImageBuffer, Rgba, RgbaImage};
use std::sync::Arc;

pub fn svg(renderer: &SvgRenderer, source: &str, side: u32) -> Arc<RenderImage> {
    let parsed = renderer
        .parse_svg(source.as_bytes())
        .expect("approved cat SVG");
    let oversampled = renderer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(
                DevicePixels((side * 4) as i32),
                DevicePixels((side * 4) as i32),
            )),
        )
        .expect("approved cat raster");
    let extent = oversampled.size(0);
    let pixels = RgbaImage::from_raw(
        extent.width.0 as u32,
        extent.height.0 as u32,
        oversampled.as_bytes(0).expect("cat SVG pixels").to_vec(),
    )
    .expect("cat SVG dimensions");
    // SvgRenderer returns straight BGRA, which is also RenderImage's format.
    Arc::new(RenderImage::new(vec![image::Frame::new(resize(
        &pixels, side,
    ))]))
}

pub fn png(pixels: &RgbaImage, side: u32) -> Arc<RenderImage> {
    let mut pixels = resize(pixels, side);
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

fn resize(source: &RgbaImage, side: u32) -> RgbaImage {
    // Filter coverage and associated color together. Straight-alpha filtering
    // would mix transparent black into the coat before the GPU composites it.
    let associated: ImageBuffer<Rgba<f32>, Vec<f32>> =
        ImageBuffer::from_fn(source.width(), source.height(), |x, y| {
            let p = source.get_pixel(x, y);
            let a = p[3] as f32 / 255.;
            Rgba([
                p[0] as f32 / 255. * a,
                p[1] as f32 / 255. * a,
                p[2] as f32 / 255. * a,
                a,
            ])
        });
    let filtered = if side > source.width() {
        // The settings PNG has only 60 source pixels. On high-DPI screens,
        // reconstruct between them without inventing sharpness or ringing.
        image::imageops::resize(
            &associated,
            side,
            side,
            image::imageops::FilterType::Triangle,
        )
    } else {
        // Integrate the exact source footprint of each destination pixel.
        // This is coverage sampling, with no blur beyond that footprint.
        let ratio_x = source.width() as f32 / side as f32;
        let ratio_y = source.height() as f32 / side as f32;
        ImageBuffer::from_fn(side, side, |x, y| {
            let left = x as f32 * ratio_x;
            let right = (x + 1) as f32 * ratio_x;
            let top = y as f32 * ratio_y;
            let bottom = (y + 1) as f32 * ratio_y;
            let mut sum = [0.; 4];
            for sy in top.floor() as u32..(bottom.ceil() as u32).min(source.height()) {
                let wy = (bottom.min((sy + 1) as f32) - top.max(sy as f32)).max(0.);
                for sx in left.floor() as u32..(right.ceil() as u32).min(source.width()) {
                    let wx = (right.min((sx + 1) as f32) - left.max(sx as f32)).max(0.);
                    let pixel = associated.get_pixel(sx, sy);
                    for c in 0..4 {
                        sum[c] += pixel[c] * wx * wy;
                    }
                }
            }
            Rgba(sum.map(|c| c / (ratio_x * ratio_y)))
        })
    };
    ImageBuffer::from_fn(side, side, |x, y| {
        let p = filtered.get_pixel(x, y);
        let alpha = (p[3].clamp(0., 1.) * 255.).round() as u8;
        if alpha == 0 {
            return Rgba([0; 4]);
        }
        Rgba([
            ((p[0] / p[3]).clamp(0., 1.) * 255.).round() as u8,
            ((p[1] / p[3]).clamp(0., 1.) * 255.).round() as u8,
            ((p[2] / p[3]).clamp(0., 1.) * 255.).round() as u8,
            alpha,
        ])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_rgb_cannot_contaminate_a_small_coat() {
        let clean = RgbaImage::from_fn(8, 8, |x, _| {
            if x < 4 {
                Rgba([40, 120, 220, 255])
            } else {
                Rgba([0; 4])
            }
        });
        let mut hidden = clean.clone();
        for p in hidden.pixels_mut().filter(|p| p[3] == 0) {
            p.0 = [255, 40, 0, 0];
        }
        let reduced = resize(&clean, 3);
        assert_eq!(reduced, resize(&hidden, 3));
        for p in reduced.pixels().filter(|p| p[3] > 0) {
            assert_eq!(&p.0[..3], &[40, 120, 220]);
        }
    }

    #[test]
    fn a_constant_gradient_stop_keeps_its_color_and_coverage() {
        let source = RgbaImage::from_pixel(60, 60, Rgba([40, 120, 220, 128]));
        for side in [22, 38, 48, 57, 76] {
            let reduced = resize(&source, side);
            assert_eq!(reduced.dimensions(), (side, side));
            assert!(reduced.pixels().all(|p| *p == Rgba([40, 120, 220, 128])));
        }
    }

    #[test]
    fn one_device_pixel_integrates_fine_detail_without_a_blur_radius() {
        let source = RgbaImage::from_fn(8, 8, |x, y| {
            let value = if (x + y) % 2 == 0 { 0 } else { 255 };
            Rgba([value, value, value, 255])
        });
        assert!(
            resize(&source, 2)
                .pixels()
                .all(|p| *p == Rgba([128, 128, 128, 255]))
        );
    }
}
