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

pub(super) fn render(shape: Shape, selected: bool) -> Result<Pixels, String> {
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
            }
        }
    }
    Ok(pixels)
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
