use super::*;

pub(super) fn text(value: &str, style: &Style) -> Result<ImageData, String> {
    if !style.italic && !style.underline && style.outline.is_none() && style.background.is_none() {
        return raster_text(value, style, style.ink(Tool::Text));
    }
    let glyphs = raster_text(value, style, [255; 4])?;
    decorate(&glyphs, value.split('\n').count(), style)
}

fn surface(width: u32, height: u32) -> Result<ImageData, String> {
    let bytes = u64::from(width) * u64::from(height) * 4;
    if width == 0
        || height == 0
        || width > 32768
        || height > 32768
        || bytes > MAX_IMAGE_BYTES as u64
    {
        return Err("Text annotation is too large".into());
    }
    Ok(ImageData {
        width,
        height,
        rgba: vec![0; bytes as usize],
    })
}

fn decorate(glyphs: &ImageData, lines: usize, style: &Style) -> Result<ImageData, String> {
    glyphs.validate()?;
    if !style.font_size.is_finite() || style.font_size <= 0. {
        return Err("Invalid annotation font size".into());
    }
    let lines = lines.max(1).min(glyphs.height as usize);
    let line_height = glyphs.height as f32 / lines as f32;
    let padding = if style.outline.is_some() {
        (style.font_size / 24.).ceil().clamp(1., 8.) as u32
    } else {
        0
    };
    let shear = if style.italic { 0.22 } else { 0. };
    let slant = (line_height * shear).ceil() as u32;
    let thickness = (style.font_size / 16.).round().clamp(1., 32.) as u32;
    let gap = (style.font_size / 24.).round().clamp(1., 16.) as u32;
    let underline_space = if style.underline { thickness + gap } else { 0 };
    let mut result = surface(
        glyphs.width + slant + padding * 2,
        glyphs.height + padding * 2 + underline_space,
    )?;
    let width = result.width as usize;
    let mut coverage = vec![0u8; width * result.height as usize];
    for y in 0..glyphs.height {
        let line = ((y as f32 / line_height) as usize).min(lines - 1);
        let bottom = ((line + 1) as f32 * line_height).min(glyphs.height as f32);
        let shift = (bottom - 1. - y as f32).max(0.) * shear;
        let dx = shift.floor() as u32 + padding;
        let fraction = shift.fract();
        for x in 0..glyphs.width {
            let alpha = glyphs.rgba[((y * glyphs.width + x) * 4 + 3) as usize];
            let index = (y + padding) as usize * width + (x + dx) as usize;
            let first = (f32::from(alpha) * (1. - fraction)).round() as u8;
            coverage[index] = coverage[index].saturating_add(first);
            if fraction > 0. {
                let second = alpha - first;
                coverage[index + 1] = coverage[index + 1].saturating_add(second);
            }
        }
    }
    if style.underline {
        let mut underlines = Vec::new();
        for line in 0..lines {
            let top = padding + (line as f32 * line_height).ceil() as u32;
            let bottom = padding + ((line + 1) as f32 * line_height).ceil() as u32;
            if let Some([left, _, right, ink_bottom]) =
                alpha_bounds(&coverage, result.width, top, bottom.min(result.height))
            {
                underlines.push((left, right, ink_bottom + gap));
            }
        }
        for (left, right, y) in underlines {
            for row in y..(y + thickness).min(result.height - padding) {
                coverage
                    [row as usize * width + left as usize..row as usize * width + right as usize]
                    .fill(255);
            }
        }
    }
    if let Some(mut color) = style.background {
        color[3] = style.opacity.unwrap_or(color[3]);
        for pixel in result.rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&color);
        }
    }
    if let Some(mut color) = style.outline {
        color[3] = style.opacity.unwrap_or(color[3]);
        let outline = dilate(&coverage, result.width, result.height, padding);
        for ((pixel, &expanded), &ink) in
            result.rgba.chunks_exact_mut(4).zip(&outline).zip(&coverage)
        {
            let mut source = color;
            source[3] = multiply_alpha(expanded.saturating_sub(ink), color[3]);
            blend(pixel, source);
        }
    }
    let color = style.ink(Tool::Text);
    for (pixel, alpha) in result.rgba.chunks_exact_mut(4).zip(coverage) {
        let mut source = color;
        source[3] = multiply_alpha(alpha, color[3]);
        blend(pixel, source);
    }
    Ok(result)
}

fn multiply_alpha(coverage: u8, opacity: u8) -> u8 {
    ((u16::from(coverage) * u16::from(opacity) + 127) / 255) as u8
}

fn alpha_bounds(alpha: &[u8], width: u32, top: u32, bottom: u32) -> Option<[u32; 4]> {
    let mut bounds = [width, bottom, 0, top];
    for y in top..bottom {
        for x in 0..width {
            if alpha[(y * width + x) as usize] != 0 {
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(x + 1);
                bounds[3] = bounds[3].max(y + 1);
            }
        }
    }
    (bounds[0] < bounds[2]).then_some(bounds)
}

fn dilate(alpha: &[u8], width: u32, height: u32, radius: u32) -> Vec<u8> {
    let mut result = alpha.to_vec();
    let r = radius as i32;
    let mut offsets = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            let weight = (radius as f32 + 1. - (dx as f32).hypot(dy as f32)).clamp(0., 1.);
            if weight > 0. {
                offsets.push((dx, dy, weight));
            }
        }
    }
    for y in 0..height {
        for x in 0..width {
            let value = alpha[(y * width + x) as usize];
            if value == 0 {
                continue;
            }
            for &(dx, dy, weight) in &offsets {
                let (tx, ty) = (x as i32 + dx, y as i32 + dy);
                if tx >= 0 && ty >= 0 && tx < width as i32 && ty < height as i32 {
                    let destination = &mut result[ty as usize * width as usize + tx as usize];
                    *destination = (*destination).max((f32::from(value) * weight).round() as u8);
                }
            }
        }
    }
    result
}

pub(crate) fn label(number: u32, letters: bool) -> String {
    if !letters || number == 0 {
        return number.to_string();
    }
    let mut remaining = number;
    let mut characters = Vec::new();
    while remaining != 0 {
        remaining -= 1;
        characters.push((b'A' + (remaining % 26) as u8) as char);
        remaining /= 26;
    }
    characters.into_iter().rev().collect()
}

pub(super) fn paint_number(image: &mut ImageData, object: &Annotation) -> Result<(), String> {
    let center = *object
        .points
        .first()
        .ok_or("Number annotation has no position")?;
    if !center.finite()
        || !object.style.font_size.is_finite()
        || !(4. ..=512.).contains(&object.style.font_size)
    {
        return Err("Invalid number annotation".into());
    }
    let radius = object.style.font_size * 0.7;
    let left = (center.x - radius - 1.).floor() as i32;
    let top = (center.y - radius - 1.).floor() as i32;
    let side = (radius * 2.).ceil() as u32 + 4;
    if left >= image.width as i32
        || top >= image.height as i32
        || left + side as i32 <= 0
        || top + side as i32 <= 0
    {
        return Ok(());
    }
    let mut mask =
        tiny_skia::Pixmap::new(side, side).ok_or("Could not allocate number annotation")?;
    let color = object.style.ink(Tool::Number);
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    let border = (object.style.font_size / 10.).max(1.);
    let path_radius = radius - if object.style.hollow { border / 2. } else { 0. };
    let path = tiny_skia::PathBuilder::from_circle(
        center.x - left as f32,
        center.y - top as f32,
        path_radius,
    )
    .ok_or("Invalid number circle")?;
    if object.style.hollow {
        mask.stroke_path(
            &path,
            &paint,
            &tiny_skia::Stroke {
                width: border,
                ..Default::default()
            },
            tiny_skia::Transform::identity(),
            None,
        );
    } else {
        mask.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::Winding,
            tiny_skia::Transform::identity(),
            None,
        );
    }
    for y in 0..mask.height() {
        for x in 0..mask.width() {
            let source = mask.pixels()[(y * mask.width() + x) as usize].demultiply();
            let (tx, ty) = (left + x as i32, top + y as i32);
            if source.alpha() == 0
                || tx < 0
                || ty < 0
                || tx >= image.width as i32
                || ty >= image.height as i32
            {
                continue;
            }
            let destination = (ty as usize * image.width as usize + tx as usize) * 4;
            blend(
                &mut image.rgba[destination..destination + 4],
                [source.red(), source.green(), source.blue(), source.alpha()],
            );
        }
    }
    let value = label(object.number, object.style.letters);
    let mut style = object.style.clone();
    style.font_size *= (1.8 / value.len().max(1) as f32).min(1.);
    let glyphs = raster_text(&value, &style, [255; 4])?;
    let alpha: Vec<_> = glyphs.rgba.chunks_exact(4).map(|p| p[3]).collect();
    let Some(bounds) = alpha_bounds(&alpha, glyphs.width, 0, glyphs.height) else {
        return Ok(());
    };
    let (width, height) = (bounds[2] - bounds[0], bounds[3] - bounds[1]);
    let available = (radius - if object.style.hollow { border } else { 0. } - 1.).max(1.) * 2.;
    let scale = (available / (width as f32).hypot(height as f32)).min(1.);
    let width = (width as f32 * scale).floor().max(1.) as u32;
    let height = (height as f32 * scale).floor().max(1.) as u32;
    let mut fitted = surface(width, height)?;
    let brightness =
        u32::from(color[0]) * 299 + u32::from(color[1]) * 587 + u32::from(color[2]) * 114;
    let ink = if object.style.hollow {
        color
    } else if brightness > 180_000 {
        [30, 30, 30, color[3]]
    } else {
        [255, 255, 255, color[3]]
    };
    for y in 0..height {
        for x in 0..width {
            let coverage = resample_alpha(&alpha, glyphs.width, bounds, x, y, width, height);
            let index = ((y * width + x) * 4) as usize;
            fitted.rgba[index..index + 4].copy_from_slice(&[
                ink[0],
                ink[1],
                ink[2],
                multiply_alpha(coverage, ink[3]),
            ]);
        }
    }
    blit(
        image,
        &fitted,
        (center.x - width as f32 / 2. + 0.5).floor() as i32,
        (center.y - height as f32 / 2. + 0.5).floor() as i32,
    );
    Ok(())
}

fn resample_alpha(
    alpha: &[u8],
    stride: u32,
    bounds: [u32; 4],
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> u8 {
    let sx = (bounds[2] - bounds[0]) as f32 / width as f32;
    let sy = (bounds[3] - bounds[1]) as f32 / height as f32;
    let left = bounds[0] as f32 + x as f32 * sx;
    let top = bounds[1] as f32 + y as f32 * sy;
    let right = (left + sx).min(bounds[2] as f32);
    let bottom = (top + sy).min(bounds[3] as f32);
    let mut sum = 0.;
    for row in top.floor() as u32..bottom.ceil() as u32 {
        for column in left.floor() as u32..right.ceil() as u32 {
            let weight = (right.min(column as f32 + 1.) - left.max(column as f32)).max(0.)
                * (bottom.min(row as f32 + 1.) - top.max(row as f32)).max(0.);
            sum += f32::from(alpha[(row * stride + column) as usize]) * weight;
        }
    }
    (sum / ((right - left) * (bottom - top)))
        .round()
        .clamp(0., 255.) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(image: &ImageData, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * image.width + x) * 4) as usize;
        image.rgba[offset..offset + 4].try_into().unwrap()
    }

    fn glyph(width: u32, height: u32, points: &[(u32, u32, u8)]) -> ImageData {
        let mut image = surface(width, height).unwrap();
        for &(x, y, alpha) in points {
            let offset = ((y * width + x) * 4) as usize;
            image.rgba[offset..offset + 4].copy_from_slice(&[255, 255, 255, alpha]);
        }
        image
    }

    #[test]
    fn letters_format_the_actual_number_without_start_offset() {
        for (number, expected) in [
            (0, "0"),
            (1, "A"),
            (26, "Z"),
            (27, "AA"),
            (52, "AZ"),
            (53, "BA"),
            (702, "ZZ"),
            (703, "AAA"),
            (18278, "ZZZ"),
            (18279, "AAAA"),
        ] {
            assert_eq!(label(number, true), expected);
            assert_eq!(label(number, false), number.to_string());
        }
        let maximum = label(u32::MAX, true);
        let decoded = maximum.bytes().fold(0u64, |value, letter| {
            value * 26 + u64::from(letter - b'A' + 1)
        });
        assert_eq!(decoded, u64::from(u32::MAX));
    }

    #[test]
    fn outline_follows_partial_glyph_coverage_without_filling_its_box() {
        let glyphs = glyph(3, 3, &[(1, 1, 128)]);
        let style = Style {
            color: [230, 20, 30, 255],
            outline: Some([10, 40, 210, 255]),
            ..Style::default()
        };
        let result = decorate(&glyphs, 1, &style).unwrap();
        assert_eq!((result.width, result.height), (5, 5));
        assert_eq!(pixel(&result, 2, 2), [230, 20, 30, 128]);
        assert_eq!(pixel(&result, 1, 2), [10, 40, 210, 128]);
        assert_eq!(pixel(&result, 0, 0), [0; 4]);
    }

    #[test]
    fn multiline_underline_uses_each_lines_visible_ink() {
        let glyphs = glyph(6, 12, &[(1, 1, 255), (2, 3, 128), (3, 7, 255), (4, 9, 128)]);
        let style = Style {
            font_size: 16.,
            underline: true,
            ..Style::default()
        };
        let result = decorate(&glyphs, 2, &style).unwrap();
        assert_eq!(pixel(&result, 1, 5), style.color);
        assert_eq!(pixel(&result, 4, 5)[3], 0);
        assert_eq!(pixel(&result, 3, 11), style.color);
        assert_eq!(pixel(&result, 1, 11)[3], 0);
    }

    #[test]
    fn italic_restarts_per_line_and_keeps_antialiased_coverage() {
        let glyphs = glyph(4, 12, &[(1, 1, 128), (1, 7, 128)]);
        let style = Style {
            italic: true,
            ..Style::default()
        };
        let result = decorate(&glyphs, 2, &style).unwrap();
        let row = |y| {
            (0..result.width)
                .map(|x| pixel(&result, x, y)[3])
                .collect::<Vec<_>>()
        };
        assert_eq!(row(1), row(7));
        assert_eq!(row(1).iter().map(|&a| u32::from(a)).sum::<u32>(), 128);
        assert!(row(1).iter().filter(|&&a| a > 0).count() > 1);
    }

    #[test]
    fn combined_effects_include_edges_and_respect_transparency() {
        let glyphs = glyph(3, 3, &[(0, 0, 255), (2, 0, 255), (0, 2, 255), (2, 2, 255)]);
        let mut style = Style {
            italic: true,
            underline: true,
            outline: Some([1, 2, 3, 255]),
            background: Some([20, 30, 40, 80]),
            ..Style::default()
        };
        let result = decorate(&glyphs, 1, &style).unwrap();
        result.validate().unwrap();
        assert!(result.width > glyphs.width && result.height > glyphs.height);
        assert!(result.rgba.chunks_exact(4).all(|p| p[3] >= 80));
        assert!(result.rgba.chunks_exact(4).any(|p| p[3] > 80));
        style.opacity = Some(0);
        let invisible = decorate(&glyphs, 1, &style).unwrap();
        assert!(invisible.rgba.chunks_exact(4).all(|p| p[3] == 0));
    }

    #[test]
    fn label_downscaling_preserves_thin_stroke_coverage() {
        let alpha = [255, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(resample_alpha(&alpha, 8, [0, 0, 8, 1], 0, 0, 1, 1), 32);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn undecorated_text_keeps_native_pixels_and_old_style_defaults() {
        let old = serde_json::json!({"color": [227,71,76,255], "width": 3., "font_size": 24., "mosaic_size": 12});
        let style: Style = serde_json::from_value(old).unwrap();
        for value in ["Arrow 42", "中文 Mixed", "第一行 A\nSecond line", ""] {
            assert_eq!(
                text(value, &style).unwrap(),
                raster_text(value, &style, style.color).unwrap()
            );
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn decorated_mixed_text_returns_finished_pixels_for_blit() {
        let style = Style {
            italic: true,
            underline: true,
            outline: Some([255, 255, 255, 255]),
            background: Some([20, 30, 40, 255]),
            ..Style::default()
        };
        let result = text("中文 A42\nMixed 第二行", &style).unwrap();
        result.validate().unwrap();
        assert!(result.rgba.chunks_exact(4).all(|p| p[3] == 255));
        assert!(
            result
                .rgba
                .chunks_exact(4)
                .any(|p| p[..3] == style.color[..3])
        );
        assert!(
            result
                .rgba
                .chunks_exact(4)
                .any(|p| p[..3] == [255, 255, 255])
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn number_fill_hollow_letters_and_large_values_stay_in_legacy_radius() {
        for size in [24., 128., 512.] {
            for letters in [false, true] {
                let extent = (size * 1.6_f32).ceil() as u32;
                let center = extent as f32 / 2.;
                let mut image = surface(extent, extent).unwrap();
                let mut object = Annotation::new(
                    Tool::Number,
                    Point::new(center, center),
                    Style {
                        font_size: size,
                        letters,
                        ..Style::default()
                    },
                );
                object.number = u32::MAX;
                paint_number(&mut image, &object).unwrap();
                assert!(
                    image
                        .rgba
                        .chunks_exact(4)
                        .any(|p| p[1] > object.style.color[1] + 10 && p[3] > 0)
                );
                for y in 0..extent {
                    for x in 0..extent {
                        if pixel(&image, x, y)[3] != 0 {
                            assert!(
                                (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center)
                                    <= size * 0.7 + 1.5
                            );
                        }
                    }
                }
                object.style.hollow = true;
                let mut hollow = surface(extent, extent).unwrap();
                paint_number(&mut hollow, &object).unwrap();
                assert_ne!(hollow, image);
                let visible = |v: &ImageData| v.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
                assert!(visible(&hollow) < visible(&image));
            }
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn number_at_image_edge_matches_the_unclipped_pixels() {
        let mut full = surface(100, 100).unwrap();
        let mut cropped = surface(50, 50).unwrap();
        let mut object = Annotation::new(Tool::Number, Point::new(50., 50.), Style::default());
        object.number = 27;
        object.style.letters = true;
        paint_number(&mut full, &object).unwrap();
        object.points[0] = Point::new(0., 0.);
        paint_number(&mut cropped, &object).unwrap();
        for y in 0..50 {
            for x in 0..50 {
                assert_eq!(pixel(&cropped, x, y), pixel(&full, x + 50, y + 50));
            }
        }
    }
}
