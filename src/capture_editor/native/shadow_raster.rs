const MAX_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) dpi: u32,
}

pub(super) struct Pixels {
    pub(super) padding: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    // UpdateLayeredWindow consumes premultiplied BGRA, including a clear hole.
    pub(super) bgra: Vec<u8>,
}

pub(super) fn render(shape: Shape, selected: bool, thumbnail: bool) -> Result<Pixels, String> {
    if shape.width == 0 || shape.height == 0 || !(48..=768).contains(&shape.dpi) {
        return Err("Invalid PIN shadow dimensions or DPI".into());
    }
    let scale = shape.dpi as f32 / 96.;
    let padding = (28. * scale).ceil() as u32;
    let width = shape
        .width
        .checked_add(padding * 2)
        .ok_or("PIN shadow is too large")?;
    let height = shape
        .height
        .checked_add(padding * 2)
        .ok_or("PIN shadow is too large")?;
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|&bytes| bytes <= MAX_BYTES)
        .ok_or("PIN shadow exceeds its pixel budget")?;
    let mut pixels = Pixels {
        padding,
        width,
        height,
        bgra: vec![0; bytes as usize],
    };
    let sigma = [8., 2.];
    let offsets = [if selected { 1. } else { 3. }, 1.];
    let horizontal: [Vec<f32>; 2] = std::array::from_fn(|layer| {
        (0..width)
            .map(|x| {
                interval_blur(
                    (x as f32 + 0.5 - padding as f32) / scale,
                    shape.width as f32 / scale,
                    sigma[layer],
                )
            })
            .collect()
    });
    let vertical: [Vec<f32>; 2] = std::array::from_fn(|layer| {
        (0..height)
            .map(|y| {
                interval_blur(
                    (y as f32 + 0.5 - padding as f32) / scale - offsets[layer],
                    shape.height as f32 / scale,
                    sigma[layer],
                )
            })
            .collect()
    });
    // Only the outside strips need work. The entire image rectangle stays clear.
    for y in 0..height {
        let ranges = if y < padding || y >= padding + shape.height {
            [0..width, 0..0]
        } else {
            [0..padding, padding + shape.width..width]
        };
        for range in ranges {
            for x in range {
                let ambient = horizontal[0][x as usize] * vertical[0][y as usize];
                let contact = horizontal[1][x as usize] * vertical[1][y as usize];
                let (color, ambient, contact) = if selected {
                    ([74u8, 112, 150], ambient * 0.28, contact * 0.10)
                } else {
                    ([18u8, 22, 28], ambient * 0.18, contact * 0.12)
                };
                let alpha = ((ambient + contact * (1. - ambient)) * 255.).round() as u8;
                let premultiply =
                    |channel| ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8;
                let index = ((y * width + x) * 4) as usize;
                pixels.bgra[index..index + 4].copy_from_slice(&[
                    premultiply(color[2]),
                    premultiply(color[1]),
                    premultiply(color[0]),
                    alpha,
                ]);
                if thumbnail {
                    thumbnail_frame(
                        &mut pixels.bgra[index..index + 4],
                        x as f32 - padding as f32,
                        y as f32 - padding as f32,
                        shape,
                        scale,
                    );
                }
            }
        }
    }
    Ok(pixels)
}

fn thumbnail_frame(pixel: &mut [u8], x: f32, y: f32, shape: Shape, scale: f32) {
    let coverage = |outset: f32| {
        let left = -outset;
        let top = -outset;
        let right = shape.width as f32 + outset;
        let bottom = shape.height as f32 + outset;
        (right.min(x + 1.) - left.max(x)).clamp(0., 1.)
            * (bottom.min(y + 1.) - top.max(y)).clamp(0., 1.)
    };
    let blue = coverage(2. * scale);
    let light = (coverage(3. * scale) - blue).clamp(0., 1.);
    let remaining = (1. - blue - light).clamp(0., 1.);
    // Premultiplied BGRA. Both bands are outside the unchanged client rectangle.
    for (index, (blue_channel, light_channel)) in [255., 133., 2., 255.]
        .into_iter()
        .zip([252., 247., 244., 255.])
        .enumerate()
    {
        pixel[index] =
            (blue_channel * blue + light_channel * light + f32::from(pixel[index]) * remaining)
                .round()
                .clamp(0., 255.) as u8;
    }
}

fn interval_blur(position: f32, length: f32, sigma: f32) -> f32 {
    let cdf = |x: f32| {
        // Smooth Gaussian CDF approximation; symmetric and stable at the tails.
        let z = x.abs() / std::f32::consts::SQRT_2;
        let t = 1. / (1. + 0.3275911 * z);
        let erf = 1.
            - (((((1.0614054 * t - 1.4531521) * t) + 1.4214138) * t - 0.28449672) * t + 0.2548296)
                * t
                * (-z * z).exp();
        0.5 * (1. + erf.copysign(x))
    };
    (cdf(position / sigma) - cdf((position - length) / sigma)).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(pixels: &Pixels, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * pixels.width + x) * 4) as usize;
        pixels.bgra[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn thumbnail_frame_is_two_logical_blue_pixels_then_one_light_pixel_outside() {
        for dpi in [96, 192] {
            let scale = dpi / 96;
            let shape = Shape {
                width: 60 * scale,
                height: 60 * scale,
                dpi,
            };
            for selected in [false, true] {
                let pixels = render(shape, selected, true).unwrap();
                let middle = pixels.padding + shape.height / 2;
                for distance in 1..=2 * scale {
                    assert_eq!(
                        pixel(&pixels, pixels.padding - distance, middle),
                        [255, 133, 2, 255]
                    );
                    assert_eq!(
                        pixel(&pixels, pixels.padding + shape.width - 1 + distance, middle),
                        [255, 133, 2, 255]
                    );
                    assert_eq!(
                        pixel(&pixels, middle, pixels.padding - distance),
                        [255, 133, 2, 255]
                    );
                    assert_eq!(
                        pixel(
                            &pixels,
                            middle,
                            pixels.padding + shape.height - 1 + distance
                        ),
                        [255, 133, 2, 255]
                    );
                }
                for distance in 2 * scale + 1..=3 * scale {
                    assert_eq!(
                        pixel(&pixels, pixels.padding - distance, middle),
                        [252, 247, 244, 255]
                    );
                }
                assert!(pixel(&pixels, pixels.padding - 3 * scale - 1, middle)[3] < 90);
                for y in pixels.padding..pixels.padding + shape.height {
                    for x in pixels.padding..pixels.padding + shape.width {
                        assert_eq!(pixel(&pixels, x, y), [0; 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn fractional_dpi_keeps_the_inner_band_and_antialiases_only_outside() {
        let shape = Shape {
            width: 75,
            height: 75,
            dpi: 120,
        };
        let pixels = render(shape, false, true).unwrap();
        let y = pixels.padding + shape.height / 2;
        assert_eq!(pixel(&pixels, pixels.padding, y), [0; 4]);
        assert_eq!(pixel(&pixels, pixels.padding - 2, y), [255, 133, 2, 255]);
        let mixed = pixel(&pixels, pixels.padding - 3, y);
        assert_eq!(mixed, [254, 190, 123, 255]);
        assert!(pixel(&pixels, pixels.padding - 4, y)[3] < 255);
    }

    #[test]
    fn frame_depends_on_entry_flag_and_preserves_the_outer_shadow() {
        for width in [60, 240] {
            let shape = Shape {
                width,
                height: 60,
                dpi: 96,
            };
            let plain = render(shape, false, false).unwrap();
            let thumbnail = render(shape, false, true).unwrap();
            let y = plain.padding + shape.height / 2;
            assert!(pixel(&plain, plain.padding - 1, y)[3] < 90);
            assert_eq!(
                pixel(&thumbnail, thumbnail.padding - 1, y),
                [255, 133, 2, 255]
            );
            assert_eq!(
                pixel(&plain, plain.padding - 8, y),
                pixel(&thumbnail, thumbnail.padding - 8, y)
            );
        }
        let shape = Shape {
            width: 60,
            height: 60,
            dpi: 96,
        };
        let resting = render(shape, false, true).unwrap();
        let selected = render(shape, true, true).unwrap();
        assert_ne!(resting.bgra, selected.bgra);
        assert_eq!(
            pixel(&resting, resting.padding - 1, resting.padding + 30),
            pixel(&selected, selected.padding - 1, selected.padding + 30)
        );
    }
}
