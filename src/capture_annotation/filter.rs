use super::*;

const PIXEL_REACH: f32 = std::f32::consts::FRAC_1_SQRT_2;

fn mask_bounds(object: &Annotation) -> Rect {
    let Some(&first) = object.points.first() else {
        return Rect::default();
    };
    if object.style.mask == Mask::Rectangle {
        return Rect::from_points(first, *object.points.last().unwrap());
    }
    let mut min = first;
    let mut max = first;
    for p in &object.points {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    Rect::from_points(min, max).expanded(object.style.brush_size as f32 / 2. + PIXEL_REACH)
}

fn integer_bounds(r: Rect) -> Rect {
    let x = r.x.floor();
    let y = r.y.floor();
    Rect {
        x,
        y,
        width: (r.x + r.width).ceil() - x,
        height: (r.y + r.height).ceil() - y,
    }
}

fn blur_radii(object: &Annotation) -> [usize; 3] {
    let strength = object.style.mosaic_size as usize;
    [strength / 2, strength / 2, strength.div_ceil(2)]
}

/// Includes every input pixel needed when this object is rendered on a cropped surface.
pub(super) fn bounds(object: &Annotation) -> Rect {
    if object.points.is_empty() {
        return Rect::default();
    }
    let mask = integer_bounds(mask_bounds(object));
    let support = match (object.style.mask, object.style.filter) {
        (_, Filter::Blur) => blur_radii(object).into_iter().sum::<usize>() as f32,
        (Mask::Stroke, Filter::Pixelate) => object.style.mosaic_size as f32,
        (Mask::Rectangle, Filter::Pixelate) => 0.,
    };
    mask.expanded(support)
}

pub(super) fn hit(object: &Annotation, p: Point, tolerance: f32) -> bool {
    if object.tool != Tool::Mosaic || object.points.is_empty() || !p.finite() {
        return false;
    }
    let tolerance = tolerance.max(0.);
    if object.style.mask == Mask::Rectangle {
        return mask_bounds(object).expanded(tolerance).contains(p);
    }
    let radius = object.style.brush_size as f32 / 2. + PIXEL_REACH + tolerance;
    distance(p, object.points[0]) <= radius
        || object
            .points
            .windows(2)
            .any(|pair| segment_distance(p, pair[0], pair[1]) <= radius)
}

#[derive(Clone, Copy)]
struct Area {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Area {
    fn clipped(r: Rect, image: &ImageData) -> Self {
        let r = r.clipped(image.width, image.height);
        Self {
            left: r.x.floor() as u32,
            top: r.y.floor() as u32,
            right: (r.x + r.width).ceil().min(image.width as f32) as u32,
            bottom: (r.y + r.height).ceil().min(image.height as f32) as u32,
        }
    }
    fn width(self) -> usize {
        (self.right - self.left) as usize
    }
    fn height(self) -> usize {
        (self.bottom - self.top) as usize
    }
    fn index(self, x: u32, y: u32) -> usize {
        (y - self.top) as usize * self.width() + (x - self.left) as usize
    }
}

fn buffer(len: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| "Could not allocate filter surface".to_owned())?;
    bytes.resize(len, 0);
    Ok(bytes)
}

fn crop(image: &ImageData, area: Area) -> Result<Vec<u8>, String> {
    let mut bytes = buffer(area.width() * area.height() * 4)?;
    for y in area.top..area.bottom {
        let source = (y as usize * image.width as usize + area.left as usize) * 4;
        let target = (y - area.top) as usize * area.width() * 4;
        bytes[target..target + area.width() * 4]
            .copy_from_slice(&image.rgba[source..source + area.width() * 4]);
    }
    Ok(bytes)
}

// A binary capsule mask covers every touched pixel, including subpixel dots and thin strokes.
fn stroke_mask(object: &Annotation, area: Area) -> Result<Vec<u8>, String> {
    let mut mask = buffer(area.width() * area.height())?;
    let radius = f64::from(object.style.brush_size) / 2. + f64::from(PIXEL_REACH);
    let segments = std::iter::once((object.points[0], object.points[0]))
        .chain(object.points.windows(2).map(|pair| (pair[0], pair[1])));
    for (a, b) in segments {
        let ax = f64::from(a.x);
        let ay = f64::from(a.y);
        let bx = f64::from(b.x);
        let by = f64::from(b.y);
        let length = (bx - ax).hypot(by - ay);
        let (nx, ny) = if length > 0. {
            (-(by - ay) / length * radius, (bx - ax) / length * radius)
        } else {
            (0., 0.)
        };
        let corners = [
            (ax + nx, ay + ny),
            (bx + nx, by + ny),
            (bx - nx, by - ny),
            (ax - nx, ay - ny),
        ];
        let top = ((ay.min(by) - radius).floor().max(f64::from(area.top))) as u32;
        let bottom =
            ((ay.max(by) + radius).ceil().min(f64::from(area.bottom))).max(f64::from(top)) as u32;
        for y in top..bottom {
            let row = f64::from(y) + 0.5;
            let mut left = f64::INFINITY;
            let mut right = f64::NEG_INFINITY;
            for (x, cy) in [(ax, ay), (bx, by)] {
                let dy = row - cy;
                if dy.abs() <= radius {
                    let reach = (radius * radius - dy * dy).max(0.).sqrt();
                    left = left.min(x - reach);
                    right = right.max(x + reach);
                }
            }
            if length > 0. {
                for edge in 0..4 {
                    let (x1, y1) = corners[edge];
                    let (x2, y2) = corners[(edge + 1) % 4];
                    if row >= y1.min(y2) && row <= y1.max(y2) {
                        if y1 == y2 {
                            left = left.min(x1.min(x2));
                            right = right.max(x1.max(x2));
                        } else {
                            let x = x1 + (row - y1) / (y2 - y1) * (x2 - x1);
                            left = left.min(x);
                            right = right.max(x);
                        }
                    }
                }
            }
            let start = ((left - 0.5).ceil().max(f64::from(area.left))) as u32;
            let end = ((right - 0.5).floor() + 1.).min(f64::from(area.right)) as u32;
            if start < end {
                let index = area.index(start, y);
                mask[index..index + (end - start) as usize].fill(1);
            }
        }
    }
    Ok(mask)
}

pub(super) fn paint(image: &mut ImageData, object: &Annotation) -> Result<(), String> {
    image.validate()?;
    object.validate()?;
    if object.tool != Tool::Mosaic {
        return Err("Filter requires a mosaic annotation".into());
    }
    if object.style.mask == Mask::Rectangle && object.style.filter == Filter::Pixelate {
        mosaic(image, object);
        return Ok(());
    }
    let output = Area::clipped(mask_bounds(object), image);
    if output.width() == 0 || output.height() == 0 {
        return Ok(());
    }
    if object.style.mask == Mask::Rectangle
        && object.style.filter == Filter::Blur
        && output.width() == image.width as usize
        && output.height() == image.height as usize
    {
        return blur(
            &mut image.rgba,
            output.width(),
            output.height(),
            blur_radii(object),
        );
    }
    let mask = if object.style.mask == Mask::Stroke {
        Some(stroke_mask(object, output)?)
    } else {
        None
    };
    if mask.as_ref().is_some_and(|mask| !mask.contains(&1)) {
        return Ok(());
    }
    let support = Area::clipped(bounds(object), image);
    let mut source = crop(image, support)?;
    if object.style.filter == Filter::Pixelate {
        pixelate_stroke(
            image,
            object,
            output,
            support,
            &source,
            mask.as_ref().unwrap(),
        );
    } else {
        blur(
            &mut source,
            support.width(),
            support.height(),
            blur_radii(object),
        )?;
        for y in output.top..output.bottom {
            for x in output.left..output.right {
                if mask.as_ref().is_some_and(|m| m[output.index(x, y)] == 0) {
                    continue;
                }
                let from = support.index(x, y) * 4;
                let to = (y as usize * image.width as usize + x as usize) * 4;
                image.rgba[to..to + 4].copy_from_slice(&source[from..from + 4]);
            }
        }
    }
    Ok(())
}

fn pixelate_stroke(
    image: &mut ImageData,
    object: &Annotation,
    output: Area,
    support: Area,
    source: &[u8],
    mask: &[u8],
) {
    let block = i64::from(object.style.mosaic_size);
    let geometry = mask_bounds(object);
    let anchor_x = geometry.x.floor() as i64;
    let anchor_y = geometry.y.floor() as i64;
    let start_x = anchor_x + (i64::from(output.left) - anchor_x).div_euclid(block) * block;
    let start_y = anchor_y + (i64::from(output.top) - anchor_y).div_euclid(block) * block;
    for by in (start_y..i64::from(output.bottom)).step_by(block as usize) {
        for bx in (start_x..i64::from(output.right)).step_by(block as usize) {
            let left = bx.max(i64::from(output.left)) as u32;
            let top = by.max(i64::from(output.top)) as u32;
            let right = (bx + block).min(i64::from(output.right)) as u32;
            let bottom = (by + block).min(i64::from(output.bottom)) as u32;
            if !(top..bottom).any(|y| {
                let start = output.index(left, y);
                mask[start..start + (right - left) as usize].contains(&1)
            }) {
                continue;
            }
            // Keep a full sample at physical edges; a narrow mask never shrinks its sample.
            let sx = bx.clamp(0, (i64::from(image.width) - block).max(0)) as u32;
            let sy = by.clamp(0, (i64::from(image.height) - block).max(0)) as u32;
            let ex = (i64::from(sx) + block).min(i64::from(image.width)) as u32;
            let ey = (i64::from(sy) + block).min(i64::from(image.height)) as u32;
            let mut sum = [0u64; 4];
            for y in sy..ey {
                for x in sx..ex {
                    let i = support.index(x, y) * 4;
                    for channel in 0..4 {
                        sum[channel] += u64::from(source[i + channel]);
                    }
                }
            }
            let count = u64::from(ex - sx) * u64::from(ey - sy);
            let color = sum.map(|value| (value / count) as u8);
            for y in top..bottom {
                for x in left..right {
                    if mask[output.index(x, y)] != 0 {
                        let i = (y as usize * image.width as usize + x as usize) * 4;
                        image.rgba[i..i + 4].copy_from_slice(&color);
                    }
                }
            }
        }
    }
}

fn blur(bytes: &mut [u8], width: usize, height: usize, radii: [usize; 3]) -> Result<(), String> {
    let mut scratch = buffer(bytes.len())?;
    for pixel in bytes.chunks_exact_mut(4) {
        if pixel[3] == 255 {
            continue;
        }
        for channel in 0..3 {
            pixel[channel] = ((u32::from(pixel[channel]) * u32::from(pixel[3]) + 127) / 255) as u8;
        }
    }
    for radius in radii {
        horizontal_pass(bytes, &mut scratch, width, radius);
        vertical_pass(&scratch, bytes, width, height, radius);
    }
    for pixel in bytes.chunks_exact_mut(4) {
        if pixel[3] == 255 {
            continue;
        }
        for channel in 0..3 {
            pixel[channel] = if pixel[3] == 0 {
                0
            } else {
                ((u32::from(pixel[channel]) * 255 + u32::from(pixel[3]) / 2) / u32::from(pixel[3]))
                    .min(255) as u8
            };
        }
    }
    Ok(())
}

// Radius <= 128. With 24 fractional bits the product fits u32 even at
// 255.5. For count <= 256 the reciprocal error adds less than 1/256 to
// the quotient. At 257, 2^24 + 1 is divisible by 257, so the error is
// even smaller. Truncation therefore matches integer division exactly.
fn average(count: usize) -> impl Fn(u32) -> u8 {
    let scale = (1u32 << 24).div_ceil(count as u32);
    move |sum| (((sum + count as u32 / 2) * scale) >> 24) as u8
}

fn horizontal_pass(source: &[u8], target: &mut [u8], width: usize, radius: usize) {
    for (row, out) in source
        .chunks_exact(width * 4)
        .zip(target.chunks_exact_mut(width * 4))
    {
        let mut sum = [0u32; 4];
        for pixel in row.chunks_exact(4).take(radius + 1) {
            for c in 0..4 {
                sum[c] += u32::from(pixel[c]);
            }
        }
        for (x, pixel) in out.chunks_exact_mut(4).enumerate() {
            let next = x + radius + 1;
            let avg = average(next.min(width) - x.saturating_sub(radius));
            for c in 0..4 {
                pixel[c] = avg(sum[c]);
            }
            if x >= radius {
                for c in 0..4 {
                    sum[c] -= u32::from(row[(x - radius) * 4 + c]);
                }
            }
            if next < width {
                for c in 0..4 {
                    sum[c] += u32::from(row[next * 4 + c]);
                }
            }
        }
    }
}

// Sweep adjacent columns together so a vertical pass consumes complete cache
// lines. The fixed tile also bounds scratch space on very wide screenshots.
fn vertical_pass(source: &[u8], target: &mut [u8], width: usize, height: usize, radius: usize) {
    const TILE: usize = 1024;
    let stride = width * 4;
    for left in (0..stride).step_by(TILE) {
        let len = TILE.min(stride - left);
        let mut sums = [0u32; TILE];
        let row = |y: usize| &source[y * stride + left..y * stride + left + len];
        for y in 0..height.min(radius + 1) {
            for (sum, &v) in sums.iter_mut().zip(row(y)) {
                *sum += u32::from(v);
            }
        }
        for y in 0..height {
            let next = y + radius + 1;
            let avg = average(next.min(height) - y.saturating_sub(radius));
            let offset = y * stride + left;
            for (v, &sum) in target[offset..offset + len].iter_mut().zip(&sums) {
                *v = avg(sum);
            }
            if y >= radius {
                for (sum, &v) in sums.iter_mut().zip(row(y - radius)) {
                    *sum -= u32::from(v);
                }
            }
            if next < height {
                for (sum, &v) in sums.iter_mut().zip(row(next)) {
                    *sum += u32::from(v);
                }
            }
        }
    }
}

#[test]
fn box_averages_match_integer_rounding_for_all_supported_windows() {
    for count in 1..=257 {
        let avg = average(count);
        for sum in 0..=255 * count as u32 {
            assert_eq!(avg(sum), ((sum + count as u32 / 2) / count as u32) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32) -> ImageData {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[
                    (x * 19 + y * 7) as u8,
                    (y * 23) as u8,
                    (x * 11) as u8,
                    255,
                ]);
            }
        }
        ImageData {
            width,
            height,
            rgba,
        }
    }

    fn object(mask: Mask, filter: Filter, points: &[(f32, f32)]) -> Annotation {
        let mut object = Annotation::new(Tool::Mosaic, Point::new(0., 0.), Style::default());
        object.points = points.iter().map(|&(x, y)| Point::new(x, y)).collect();
        object.style.mask = mask;
        object.style.filter = filter;
        object.style.mosaic_size = 8;
        object.style.brush_size = 7;
        object
    }

    fn pixel(image: &ImageData, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * image.width as usize + x as usize) * 4;
        image.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn rectangle_pixelate_is_byte_identical_to_legacy() {
        for points in [
            [(1.25, 2.5), (12.75, 10.25)],
            [(-4.5, -3.25), (6.75, 9.5)],
            [(14., 12.), (3., 1.)],
        ] {
            for size in [2, 8, 256] {
                let mut annotation = object(Mask::Rectangle, Filter::Pixelate, &points);
                annotation.style.mosaic_size = size;
                annotation.style.color[3] = 0;
                annotation.style.opacity = Some(0);
                annotation.style.dashed = true;
                let mut expected = image(16, 13);
                let mut actual = expected.clone();
                mosaic(&mut expected, &annotation);
                paint(&mut actual, &annotation).unwrap();
                assert_eq!(actual, expected);
            }
        }
        let mut actual = ImageData {
            width: 2,
            height: 2,
            rgba: [
                [0, 20, 40, 255],
                [40, 60, 80, 255],
                [80, 100, 120, 255],
                [120, 140, 160, 255],
            ]
            .concat(),
        };
        paint(
            &mut actual,
            &object(Mask::Rectangle, Filter::Pixelate, &[(0., 0.), (2., 2.)]),
        )
        .unwrap();
        assert_eq!(actual.rgba, [60, 80, 100, 255].repeat(4));
    }

    #[test]
    fn blur_spreads_an_impulse_smoothly_without_block_steps() {
        let mut actual = ImageData {
            width: 33,
            height: 1,
            rgba: [0, 0, 0, 255].repeat(33),
        };
        actual.rgba[16 * 4] = 255;
        let mut annotation = object(Mask::Rectangle, Filter::Blur, &[(3., 0.), (30., 1.)]);
        annotation.style.mosaic_size = 2;
        paint(&mut actual, &annotation).unwrap();
        let red: Vec<_> = (13..20).map(|x| pixel(&actual, x, 0)[0]).collect();
        assert_eq!(red, [9, 28, 57, 66, 57, 28, 9]);
        assert!(actual.rgba.chunks_exact(4).all(|p| p[3] == 255));
        assert_eq!(pixel(&actual, 12, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn thin_stroke_and_single_dot_have_hard_continuous_coverage() {
        let mut checker = ImageData {
            width: 16,
            height: 8,
            rgba: Vec::new(),
        };
        for y in 0..8 {
            for x in 0..16 {
                let value = if (x + y) % 2 == 0 { 0 } else { 255 };
                checker.rgba.extend_from_slice(&[value, value, value, 255]);
            }
        }
        let original = checker.clone();
        let mut annotation = object(Mask::Stroke, Filter::Pixelate, &[(-2., 4.), (18., 4.)]);
        annotation.style.mosaic_size = 2;
        annotation.style.brush_size = 1;
        annotation.style.color = [0; 4];
        annotation.style.opacity = Some(0);
        annotation.style.dashed = true;
        annotation.style.soft = true;
        annotation.style.hollow = true;
        paint(&mut checker, &annotation).unwrap();
        for x in 0..16 {
            assert_eq!(pixel(&checker, x, 3), [127, 127, 127, 255]);
            assert_eq!(pixel(&checker, x, 4), [127, 127, 127, 255]);
            assert_eq!(pixel(&checker, x, 0), pixel(&original, x, 0));
        }
        annotation.points = vec![Point::new(0.2, 0.2)];
        let mut dot = original.clone();
        paint(&mut dot, &annotation).unwrap();
        assert_eq!(pixel(&dot, 0, 0), [127, 127, 127, 255]);
        assert_eq!(pixel(&dot, 5, 5), pixel(&original, 5, 5));
    }

    #[test]
    fn partial_edge_blocks_sample_original_neighbors_before_any_writes() {
        let mut actual = ImageData {
            width: 5,
            height: 3,
            rgba: Vec::new(),
        };
        for _ in 0..3 {
            for x in 0..5 {
                actual.rgba.extend_from_slice(&[x * 40, 0, 0, 255]);
            }
        }
        let mut annotation = object(Mask::Stroke, Filter::Pixelate, &[(1.3, 1.5), (4.5, 1.5)]);
        annotation.style.brush_size = 1;
        annotation.style.mosaic_size = 4;
        paint(&mut actual, &annotation).unwrap();
        assert_eq!(pixel(&actual, 1, 1), [60, 0, 0, 255]);
        assert_eq!(pixel(&actual, 4, 1), [100, 0, 0, 255]);
    }

    #[test]
    fn diagonal_stroke_covers_its_full_length_without_dashes() {
        let mut actual = ImageData {
            width: 16,
            height: 16,
            rgba: Vec::new(),
        };
        for y in 0..16 {
            for x in 0..16 {
                let value = if (x + y) % 2 == 0 { 0 } else { 255 };
                actual.rgba.extend_from_slice(&[value, value, value, 255]);
            }
        }
        let mut annotation = object(Mask::Stroke, Filter::Pixelate, &[(-2., -2.), (18., 18.)]);
        annotation.style.mosaic_size = 2;
        annotation.style.brush_size = 1;
        annotation.style.dashed = true;
        paint(&mut actual, &annotation).unwrap();
        for at in 0..16 {
            assert_eq!(pixel(&actual, at, at), [127, 127, 127, 255]);
        }
        assert_eq!(pixel(&actual, 15, 0), [255, 255, 255, 255]);
    }

    #[test]
    fn support_crops_produce_the_same_pixels_as_full_surfaces() {
        for mask in [Mask::Rectangle, Mask::Stroke] {
            for filter in [Filter::Pixelate, Filter::Blur] {
                for points in [
                    [(30.25, 25.75), (46.75, 37.25)],
                    [(-2.25, -1.75), (15.5, 12.25)],
                    [(66.25, 49.5), (82.25, 66.5)],
                ] {
                    let annotation = object(mask, filter, &points);
                    let source = image(80, 64);
                    let support = bounds(&annotation).clipped(source.width, source.height);
                    let origin = Point::new(support.x.floor(), support.y.floor());
                    let mut local = Document::crop_area(&source, support).unwrap();
                    let mut shifted = annotation.clone();
                    for p in &mut shifted.points {
                        p.x -= origin.x;
                        p.y -= origin.y;
                    }
                    let mut full = source.clone();
                    paint(&mut full, &annotation).unwrap();
                    paint(&mut local, &shifted).unwrap();
                    assert_eq!(
                        local,
                        Document::crop_area(&full, support).unwrap(),
                        "{mask:?} {filter:?} {points:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn blur_uses_current_composited_pixels_and_ignores_style_alpha() {
        let mut actual = ImageData {
            width: 24,
            height: 8,
            rgba: [0, 0, 0, 255].repeat(24 * 8),
        };
        for y in 0..8 {
            for x in 12..24 {
                let i = (y * 24 + x) * 4;
                actual.rgba[i] = 240;
            }
        }
        let mut annotation = object(Mask::Rectangle, Filter::Blur, &[(8., 1.), (16., 7.)]);
        annotation.style.mosaic_size = 4;
        let mut expected = actual.clone();
        paint(&mut expected, &annotation).unwrap();
        annotation.style.color[3] = 0;
        annotation.style.opacity = Some(0);
        annotation.style.dashed = true;
        paint(&mut actual, &annotation).unwrap();
        assert_eq!(actual, expected);
        assert!(pixel(&actual, 11, 4)[0] > 0);
        assert!(pixel(&actual, 12, 4)[0] < 240);
        assert_eq!(pixel(&actual, 7, 4), [0, 0, 0, 255]);
        assert_eq!(pixel(&actual, 16, 4), [240, 0, 0, 255]);
    }

    #[test]
    fn large_blur_preserves_constant_translucent_color_without_style_fading() {
        let mut actual = ImageData {
            width: 19,
            height: 13,
            rgba: [255, 0, 0, 128].repeat(19 * 13),
        };
        let original = actual.clone();
        let mut annotation = object(Mask::Stroke, Filter::Blur, &[(0., 0.), (18., 12.)]);
        annotation.style.mosaic_size = 256;
        annotation.style.brush_size = 512;
        paint(&mut actual, &annotation).unwrap();
        assert_eq!(actual, original);
    }

    #[test]
    fn full_blur_matches_overlapping_partial_blurs() {
        let mut original = image(31, 17);
        for alpha in original.rgba.iter_mut().skip(3).step_by(12) {
            *alpha = 80;
        }
        let mut full = original.clone();
        let rect = |left, right| object(Mask::Rectangle, Filter::Blur, &[(left, 0.), (right, 17.)]);
        paint(&mut full, &rect(-1., 32.)).unwrap();
        for (left, right) in [(0, 20), (11, 31)] {
            let mut partial = original.clone();
            paint(&mut partial, &rect(left as f32, right as f32)).unwrap();
            for y in 0..17 {
                for x in 0..31 {
                    let expected = if (left..right).contains(&x) {
                        &full
                    } else {
                        &original
                    };
                    assert_eq!(pixel(&partial, x, y), pixel(expected, x, y));
                }
            }
        }
    }

    #[test]
    fn blur_does_not_bleed_hidden_rgb_from_transparent_source_pixels() {
        let mut actual = ImageData {
            width: 24,
            height: 1,
            rgba: [255, 0, 0, 0].repeat(12),
        };
        actual.rgba.extend_from_slice(&[0, 0, 255, 255].repeat(12));
        let mut annotation = object(Mask::Rectangle, Filter::Blur, &[(4., 0.), (20., 1.)]);
        annotation.style.mosaic_size = 4;
        paint(&mut actual, &annotation).unwrap();
        let mixed = pixel(&actual, 11, 0);
        assert_eq!(mixed[0], 0);
        assert_eq!(mixed[2], 255);
        assert!(mixed[3] > 0 && mixed[3] < 255);
    }

    #[test]
    fn hit_tracks_the_actual_stroke_instead_of_its_bounding_rectangle() {
        let mut annotation = object(
            Mask::Stroke,
            Filter::Blur,
            &[(4., 4.), (10., 4.), (10., 10.)],
        );
        annotation.style.brush_size = 2;
        assert!(hit(&annotation, Point::new(7., 4.), 0.));
        assert!(hit(&annotation, Point::new(10.5, 8.), 0.));
        assert!(!hit(&annotation, Point::new(4., 10.), 0.));
        assert!(hit(&annotation, Point::new(7., 7.), 2.));
        annotation.points.truncate(1);
        assert!(hit(&annotation, Point::new(4., 4.), 0.));
        assert!(!hit(&annotation, Point::new(10., 10.), 0.));
        annotation.style.mask = Mask::Rectangle;
        annotation.points.push(Point::new(10., 10.));
        assert!(hit(&annotation, Point::new(7., 7.), 0.));
        assert!(!hit(&annotation, Point::new(11., 7.), 0.));
    }

    #[test]
    fn invalid_data_is_rejected_before_mutation_and_offscreen_strokes_are_noops() {
        let original = image(8, 8);
        let mut actual = original.clone();
        let mut annotation = object(Mask::Stroke, Filter::Blur, &[(f32::NAN, 2.)]);
        assert!(paint(&mut actual, &annotation).is_err());
        assert_eq!(actual, original);
        annotation.points = vec![Point::new(-100., -100.), Point::new(-50., -50.)];
        paint(&mut actual, &annotation).unwrap();
        assert_eq!(actual, original);
    }
}
