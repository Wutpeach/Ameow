use super::*;
use std::{
    collections::VecDeque,
    hash::{Hash, Hasher},
    sync::Arc,
};

pub(super) struct TextRaster(pub Arc<dyn PlatformTextSystem>);
impl Global for TextRaster {}

const MAX_ROWS: usize = 12;
const MAX_SPRITES: usize = 64;

#[derive(Default)]
pub(super) struct Cache {
    rows: VecDeque<(u64, Mask)>,
    sprites: VecDeque<((u64, u8, u8, bool), Arc<RenderImage>)>,
}

struct Mask {
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

impl Mask {
    fn new(
        row: &ShapedLine,
        height: Pixels,
        dpi: f32,
        pad: usize,
        text: &dyn PlatformTextSystem,
    ) -> Option<Self> {
        let width = (row.width().as_f32() * dpi).ceil() as usize + 2 * pad;
        let height_px = (height.as_f32() * dpi).ceil() as usize + 2 * pad;
        if width > 2400 || height_px > 160 {
            return None;
        }
        let baseline = ((height + row.ascent - row.descent) / 2.).as_f32();
        let mut alpha = vec![0u8; width * height_px];
        let mut glyphs = HashMap::new();
        for run in &row.runs {
            for glyph in &run.glyphs {
                let params = RenderGlyphParams {
                    font_id: run.font_id,
                    glyph_id: glyph.id,
                    font_size: row.font_size,
                    subpixel_variant: point(0, 0),
                    scale_factor: dpi,
                    is_emoji: false,
                    subpixel_rendering: false,
                    dilation: 0,
                };
                let (bounds, bytes) = match glyphs.entry((run.font_id, glyph.id)) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let bounds = text.glyph_raster_bounds(&params).ok()?;
                        let bytes = if bounds.size.width.0 == 0 || bounds.size.height.0 == 0 {
                            Vec::new()
                        } else {
                            let (size, bytes) = text.rasterize_glyph(&params, bounds).ok()?;
                            if size != bounds.size
                                || bytes.len() != (size.width.0 * size.height.0) as usize
                            {
                                return None;
                            }
                            bytes
                        };
                        entry.insert((bounds, bytes))
                    }
                };
                if bytes.is_empty() {
                    continue;
                }
                let x = (glyph.position.x.as_f32() * dpi).round() as i32
                    + bounds.origin.x.0
                    + pad as i32;
                let y = ((baseline + glyph.position.y.as_f32()) * dpi).round() as i32
                    + bounds.origin.y.0
                    + pad as i32;
                let stride = bounds.size.width.0 as usize;
                for (dy, row) in bytes.chunks_exact(stride).enumerate() {
                    let ty = y + dy as i32;
                    if !(0..height_px as i32).contains(&ty) {
                        continue;
                    }
                    for (dx, &a) in row.iter().enumerate() {
                        let tx = x + dx as i32;
                        if (0..width as i32).contains(&tx) {
                            let dst = &mut alpha[ty as usize * width + tx as usize];
                            *dst =
                                (u16::from(a) + u16::from(*dst) * (255 - u16::from(a)) / 255) as u8;
                        }
                    }
                }
            }
        }
        Some(Self {
            width,
            height: height_px,
            alpha,
        })
    }

    fn sprite(&self, sigma: f32, opacity: f32, color: Hsla) -> Arc<RenderImage> {
        // Three running box filters approximate a Gaussian (variance adds).
        let radius = ((4. * sigma * sigma + 1.).sqrt() - 1.) / 2.;
        let inner = radius.floor() as usize;
        let variance = |r: usize| (r * (r + 1)) as f32 / 3.;
        let large = (3. * (sigma * sigma / 3. - variance(inner))
            / (variance(inner + 1) - variance(inner)))
        .round()
        .clamp(0., 3.) as usize;
        let mut alpha = self.alpha.clone();
        let mut scratch = vec![0; alpha.len()];
        for pass in 0..3 {
            let radius = inner + usize::from(pass < large);
            if radius == 0 {
                continue;
            }
            for (line, output) in alpha
                .chunks_exact(self.width)
                .zip(scratch.chunks_exact_mut(self.width))
            {
                blur_row(line, output, radius);
            }
            let divisor = (2 * radius + 1) as u32;
            let mut sums = vec![0u32; self.width];
            for line in scratch.chunks_exact(self.width).take(radius) {
                for (sum, &a) in sums.iter_mut().zip(line) {
                    *sum += u32::from(a);
                }
            }
            for (y, output) in alpha.chunks_exact_mut(self.width).enumerate() {
                let add = (y + radius < self.height).then(|| &scratch[(y + radius) * self.width..]);
                let remove = (y > radius).then(|| &scratch[(y - radius - 1) * self.width..]);
                if let Some(add) = add {
                    for (sum, &a) in sums.iter_mut().zip(add) {
                        *sum += u32::from(a);
                    }
                }
                if let Some(remove) = remove {
                    for (sum, &a) in sums.iter_mut().zip(remove) {
                        *sum -= u32::from(a);
                    }
                }
                for (out, &sum) in output.iter_mut().zip(&sums) {
                    *out = (sum / divisor) as u8;
                }
            }
        }
        let color = Rgba::from(color);
        let [b, g, r] = [color.b, color.g, color.r].map(|c| (255. * c).round() as u8);
        let pixels = alpha
            .into_iter()
            .flat_map(|a| [b, g, r, (f32::from(a) * opacity).round() as u8])
            .collect();
        let img =
            image::RgbaImage::from_raw(self.width as u32, self.height as u32, pixels).unwrap();
        Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
    }
}

fn blur_row(input: &[u8], output: &mut [u8], radius: usize) {
    let divisor = (radius * 2 + 1) as u32;
    let mut sum: u32 = input.iter().take(radius).map(|&a| u32::from(a)).sum();
    for (x, out) in output.iter_mut().enumerate() {
        if let Some(&a) = input.get(x + radius) {
            sum += u32::from(a);
        }
        if x > radius {
            sum -= u32::from(input[x - radius - 1]);
        }
        *out = (sum / divisor) as u8;
    }
}

impl Cache {
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub(super) fn counts(&self) -> [usize; 2] {
        [self.rows.len(), self.sprites.len()]
    }

    pub(super) fn image(
        &mut self,
        row: &ShapedLine,
        height: Pixels,
        sigma: f32,
        alpha: f32,
        p: Palette,
        window: &mut Window,
        cx: &App,
    ) -> Option<(Arc<RenderImage>, Pixels, Size<Pixels>)> {
        if sigma < 0.20
            || row
                .runs
                .iter()
                .any(|run| run.glyphs.iter().any(|glyph| glyph.is_emoji))
        {
            return None;
        }
        let dpi = window.scale_factor().clamp(1.5, 2.);
        let pad = (6. * dpi).ceil() as usize;
        let mut key = std::hash::DefaultHasher::new();
        row.text.hash(&mut key);
        for n in [dpi, height.as_f32(), row.font_size.as_f32()] {
            n.to_bits().hash(&mut key);
        }
        for run in &row.runs {
            run.font_id.hash(&mut key);
            for glyph in &run.glyphs {
                glyph.id.hash(&mut key);
                glyph.position.x.as_f32().to_bits().hash(&mut key);
                glyph.position.y.as_f32().to_bits().hash(&mut key);
            }
        }
        let key = key.finish();
        let sigma_step = (sigma * 5.).round().max(1.) as u8;
        let opacity_step = (alpha * 32.).round() as u8;
        let variant = (key, sigma_step, opacity_step, p.night);
        if let Some(at) = self.sprites.iter().position(|(k, _)| *k == variant) {
            let image = self.sprites.remove(at)?.1;
            let size = image.size(0).map(|value| px(value.0 as f32 / dpi));
            self.sprites.push_front((variant, image.clone()));
            return Some((image, px(pad as f32 / dpi), size));
        }
        if let Some(at) = self.rows.iter().position(|(k, _)| *k == key) {
            let row = self.rows.remove(at)?;
            self.rows.push_front(row);
        } else {
            let text = &cx.try_global::<TextRaster>()?.0;
            self.rows
                .push_front((key, Mask::new(row, height, dpi, pad, text.as_ref())?));
            self.rows.truncate(MAX_ROWS);
        }
        let mask = &self.rows.front()?.1;
        let image = mask.sprite(
            f32::from(sigma_step) * dpi / 5.,
            f32::from(opacity_step) / 32.,
            p.primary_text(),
        );
        let size = image.size(0).map(|value| px(value.0 as f32 / dpi));
        self.sprites.push_front((variant, image.clone()));
        if self.sprites.len() > MAX_SPRITES {
            let (_, old) = self.sprites.pop_back()?;
            let _ = window.drop_image(old);
        }
        Some((image, px(pad as f32 / dpi), size))
    }
}
