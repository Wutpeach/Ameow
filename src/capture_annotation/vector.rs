use super::*;

struct Geometry {
    strokes: Vec<tiny_skia::Path>,
    solids: Vec<tiny_skia::Path>,
    wash: Option<tiny_skia::Path>,
    stroke: tiny_skia::Stroke,
    feather: usize,
}

pub(super) fn paint(image: &mut ImageData, object: &Annotation) -> Result<(), String> {
    image.validate()?;
    object.validate()?;
    let geometry = geometry(object)?;
    let bounds = object.paint_bounds().clipped(image.width, image.height);
    let left = bounds.x.floor() as u32;
    let top = bounds.y.floor() as u32;
    let right = (bounds.x + bounds.width).ceil().min(image.width as f32) as u32;
    let bottom = (bounds.y + bounds.height).ceil().min(image.height as f32) as u32;
    if right <= left || bottom <= top {
        return Ok(());
    }
    // Keep the blur input outside the image so cropped PINs retain the same edge pixels.
    let margin = (geometry.feather * 3) as u32;
    // Rasterize in object coordinates. Clipping a path before anti-aliasing changes its edge
    // coverage when a PIN starts halfway through the stroke. Bound the offscreen allocation.
    let full = object.paint_bounds();
    let mut x = full.x.floor() as i32;
    let mut y = full.y.floor() as i32;
    let mut width = ((full.x + full.width).ceil() as i32 - x) as u32;
    let mut height = ((full.y + full.height).ceil() as i32 - y) as u32;
    if u64::from(width) * u64::from(height)
        > u64::from(right - left) * u64::from(bottom - top) + 4_194_304
    {
        x = left as i32;
        y = top as i32;
        width = right - left;
        height = bottom - top;
    }
    let mut surface = tiny_skia::Pixmap::new(width + margin * 2, height + margin * 2)
        .ok_or("Could not allocate annotation surface")?;
    let transform =
        tiny_skia::Transform::from_translate(margin as f32 - x as f32, margin as f32 - y as f32);
    draw(&mut surface, &geometry, transform, 0., false);
    let mut coverage: Vec<u8> = if geometry.feather > 0 || geometry.wash.is_some() {
        surface.pixels().iter().map(|pixel| pixel.alpha()).collect()
    } else {
        Vec::new()
    };
    if geometry.feather > 0 {
        feather(
            &mut coverage,
            surface.width() as usize,
            surface.height() as usize,
            geometry.feather,
        );
    }
    if let Some(wash) = &geometry.wash {
        surface.fill(tiny_skia::Color::TRANSPARENT);
        surface.fill_path(
            wash,
            &white(),
            tiny_skia::FillRule::Winding,
            transform,
            None,
        );
        for (coverage, pixel) in coverage.iter_mut().zip(surface.pixels()) {
            *coverage = (*coverage).max((u16::from(pixel.alpha()) * 18 / 100) as u8);
        }
    }
    // Apply ink after joining coverage, including self-intersections and arrowheads.
    let ink = object.style.ink(object.tool);
    for row in 0..(bottom - top) as usize {
        let destination = ((top as usize + row) * image.width as usize + left as usize) * 4;
        let count = (right - left) as usize;
        let source = (row + (top as i32 - y) as usize + margin as usize) * surface.width() as usize
            + (left as i32 - x) as usize
            + margin as usize;
        for (offset, pixel) in image.rgba[destination..destination + count * 4]
            .chunks_exact_mut(4)
            .enumerate()
        {
            let index = source + offset;
            let amount = if coverage.is_empty() {
                surface.pixels()[index].alpha()
            } else {
                coverage[index]
            };
            let alpha = ((u16::from(ink[3]) * u16::from(amount) + 127) / 255) as u8;
            if alpha != 0 {
                blend(pixel, [ink[0], ink[1], ink[2], alpha]);
            }
        }
    }
    Ok(())
}

pub(super) fn hit(object: &Annotation, p: Point, tolerance: f32) -> bool {
    if !p.finite() || !tolerance.is_finite() || object.validate().is_err() {
        return false;
    }
    let Ok(geometry) = geometry(object) else {
        return false;
    };
    let tolerance = tolerance.max(0.);
    if !object.paint_bounds().expanded(tolerance).contains(p) {
        return false;
    }
    let margin = geometry.feather * 3;
    let side = (margin * 2 + 1) as u32;
    let Some(mut surface) = tiny_skia::Pixmap::new(side, side) else {
        return false;
    };
    let transform =
        tiny_skia::Transform::from_translate(margin as f32 + 0.5 - p.x, margin as f32 + 0.5 - p.y);
    draw(&mut surface, &geometry, transform, tolerance, true);
    let mut coverage: Vec<u8> = surface.pixels().iter().map(|pixel| pixel.alpha()).collect();
    if geometry.feather > 0 {
        feather(
            &mut coverage,
            side as usize,
            side as usize,
            geometry.feather,
        );
    }
    coverage[margin * side as usize + margin] > 0
}

fn white() -> tiny_skia::Paint<'static> {
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    paint
}

fn geometry(object: &Annotation) -> Result<Geometry, String> {
    let Some(&first) = object.points.first() else {
        return Err("Empty vector annotation".into());
    };
    let last = *object.points.last().unwrap();
    let style = &object.style;
    let pen = matches!(object.tool, Tool::Pen | Tool::Highlight);
    let square = pen && style.brush == Brush::Square;
    let soft = object.tool == Tool::Pen && style.soft;
    let mut stroke = tiny_skia::Stroke {
        width: style.width,
        line_cap: if square {
            tiny_skia::LineCap::Square
        } else {
            tiny_skia::LineCap::Round
        },
        line_join: if square {
            tiny_skia::LineJoin::Bevel
        } else {
            tiny_skia::LineJoin::Round
        },
        ..Default::default()
    };
    if style.dashed && !soft {
        stroke.dash = tiny_skia::StrokeDash::new(vec![style.width * 3., style.width * 2.], 0.);
    }
    let mut result = Geometry {
        strokes: Vec::new(),
        solids: Vec::new(),
        wash: None,
        stroke,
        feather: if soft {
            (style.width * 0.12).ceil().max(1.) as usize
        } else {
            0
        },
    };
    match object.tool {
        Tool::Arrow | Tool::Pen | Tool::Highlight => {
            if object
                .points
                .iter()
                .all(|point| distance(first, *point) < 0.01)
            {
                let path = if square {
                    tiny_skia::Rect::from_xywh(
                        first.x - style.width / 2.,
                        first.y - style.width / 2.,
                        style.width,
                        style.width,
                    )
                    .map(tiny_skia::PathBuilder::from_rect)
                } else {
                    tiny_skia::PathBuilder::from_circle(first.x, first.y, style.width / 2.)
                };
                if let Some(path) = path {
                    result.solids.push(path);
                }
            } else {
                let mut path = tiny_skia::PathBuilder::new();
                path.move_to(first.x, first.y);
                for point in &object.points[1..] {
                    path.line_to(point.x, point.y);
                }
                if let Some(path) = path.finish() {
                    result.strokes.push(path);
                }
            }
            if object.tool == Tool::Arrow && distance(first, last) > 1. {
                if style.direction != Direction::Line {
                    arrow_head(&mut result, first, last, style);
                }
                if style.direction == Direction::Both {
                    arrow_head(&mut result, last, first, style);
                }
            }
        }
        Tool::RegionOutline | Tool::RegionFill => {
            let rect = Rect::from_points(first, last);
            let path = region_path(rect, style).ok_or("Invalid vector region")?;
            if object.tool == Tool::RegionFill {
                result.solids.push(path);
            } else {
                if style.fill {
                    result.wash = Some(path.clone());
                }
                result.strokes.push(path);
            }
        }
        _ => return Err("Unsupported vector annotation tool".into()),
    }
    Ok(result)
}

fn arrow_head(geometry: &mut Geometry, from: Point, tip: Point, style: &Style) {
    let angle = (tip.y - from.y).atan2(tip.x - from.x);
    let length = (style.width * 4.).max(10.).min(distance(from, tip) * 0.8);
    let a = Point::new(
        tip.x - length * (angle - 0.45).cos(),
        tip.y - length * (angle - 0.45).sin(),
    );
    let b = Point::new(
        tip.x - length * (angle + 0.45).cos(),
        tip.y - length * (angle + 0.45).sin(),
    );
    let mut path = tiny_skia::PathBuilder::new();
    if style.tip == Tip::Solid {
        path.move_to(tip.x, tip.y);
        path.line_to(a.x, a.y);
        path.line_to(b.x, b.y);
        path.close();
        if let Some(path) = path.finish() {
            geometry.solids.push(path);
        }
    } else {
        path.move_to(a.x, a.y);
        path.line_to(tip.x, tip.y);
        path.line_to(b.x, b.y);
        // Heads stay continuous even when the shaft is dashed.
        if let Some(path) = path.finish() {
            if let Some(outline) = path.stroke(
                &tiny_skia::Stroke {
                    dash: None,
                    ..geometry.stroke.clone()
                },
                1.,
            ) {
                geometry.solids.push(outline);
            }
        }
    }
}

fn region_path(rect: Rect, style: &Style) -> Option<tiny_skia::Path> {
    let width = rect.width.max(0.1);
    let height = rect.height.max(0.1);
    let bounds = tiny_skia::Rect::from_xywh(rect.x, rect.y, width, height)?;
    if style.shape == Shape::Ellipse {
        return tiny_skia::PathBuilder::from_oval(bounds);
    }
    let radius = (style.radius as f32).min(width.min(height) / 2.);
    if radius == 0. {
        return Some(tiny_skia::PathBuilder::from_rect(bounds));
    }
    let (x, y, right, bottom) = (rect.x, rect.y, rect.x + width, rect.y + height);
    let k = radius * 0.552_284_8;
    let mut path = tiny_skia::PathBuilder::new();
    path.move_to(x + radius, y);
    path.line_to(right - radius, y);
    path.cubic_to(
        right - radius + k,
        y,
        right,
        y + radius - k,
        right,
        y + radius,
    );
    path.line_to(right, bottom - radius);
    path.cubic_to(
        right,
        bottom - radius + k,
        right - radius + k,
        bottom,
        right - radius,
        bottom,
    );
    path.line_to(x + radius, bottom);
    path.cubic_to(
        x + radius - k,
        bottom,
        x,
        bottom - radius + k,
        x,
        bottom - radius,
    );
    path.line_to(x, y + radius);
    path.cubic_to(x, y + radius - k, x + radius - k, y, x + radius, y);
    path.close();
    path.finish()
}

fn draw(
    surface: &mut tiny_skia::Pixmap,
    geometry: &Geometry,
    transform: tiny_skia::Transform,
    tolerance: f32,
    picking: bool,
) {
    let paint = white();
    let mut stroke = geometry.stroke.clone();
    if picking {
        stroke.dash = None;
    }
    stroke.width += tolerance * 2.;
    for path in &geometry.strokes {
        surface.stroke_path(path, &paint, &stroke, transform, None);
    }
    for path in geometry.solids.iter().chain(if picking {
        geometry.wash.as_ref()
    } else {
        None
    }) {
        surface.fill_path(path, &paint, tiny_skia::FillRule::Winding, transform, None);
        if tolerance > 0. {
            surface.stroke_path(
                path,
                &paint,
                &tiny_skia::Stroke {
                    width: tolerance * 2.,
                    line_cap: tiny_skia::LineCap::Round,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Default::default()
                },
                transform,
                None,
            );
        }
    }
}

fn feather(coverage: &mut [u8], width: usize, height: usize, radius: usize) {
    let mut buffer = vec![0u8; coverage.len()];
    let divisor = (radius * 2 + 1) as u32;
    for _ in 0..3 {
        for y in 0..height {
            let row = y * width;
            let mut sum: u32 = coverage[row..row + (radius + 1).min(width)]
                .iter()
                .map(|v| u32::from(*v))
                .sum();
            for x in 0..width {
                buffer[row + x] = ((sum + divisor / 2) / divisor) as u8;
                if x >= radius {
                    sum -= u32::from(coverage[row + x - radius]);
                }
                if x + radius + 1 < width {
                    sum += u32::from(coverage[row + x + radius + 1]);
                }
            }
        }
        for x in 0..width {
            let mut sum: u32 = (0..(radius + 1).min(height))
                .map(|y| u32::from(buffer[y * width + x]))
                .sum();
            for y in 0..height {
                coverage[y * width + x] = ((sum + divisor / 2) / divisor) as u8;
                if y >= radius {
                    sum -= u32::from(buffer[(y - radius) * width + x]);
                }
                if y + radius + 1 < height {
                    sum += u32::from(buffer[(y + radius + 1) * width + x]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(tool: Tool, points: &[[f32; 2]]) -> Annotation {
        let mut object = Annotation::new(
            tool,
            Point::new(points[0][0], points[0][1]),
            Style::default(),
        );
        object.points = points.iter().map(|p| Point::new(p[0], p[1])).collect();
        object.style.width = 6.;
        object.style.color = [200, 40, 20, 128];
        object
    }
    fn rendered(object: &Annotation) -> ImageData {
        let mut image = ImageData {
            width: 160,
            height: 120,
            rgba: vec![0; 160 * 120 * 4],
        };
        paint(&mut image, object).unwrap();
        image
    }
    fn alpha(image: &ImageData, x: usize, y: usize) -> u8 {
        image.rgba[(y * image.width as usize + x) * 4 + 3]
    }
    fn picked(object: &Annotation, x: usize, y: usize) -> bool {
        hit(object, Point::new(x as f32 + 0.5, y as f32 + 0.5), 0.)
    }

    #[test]
    fn arrow_directions_and_open_tips_change_pixels_and_hit_geometry() {
        let mut arrow = object(Tool::Arrow, &[[24., 48.], [104., 48.]]);
        arrow.style.direction = Direction::Line;
        assert_eq!(alpha(&rendered(&arrow), 85, 43), 0);
        assert!(!picked(&arrow, 85, 43));
        arrow.style.direction = Direction::Forward;
        assert!(alpha(&rendered(&arrow), 85, 43) > 0);
        assert!(picked(&arrow, 85, 43));
        assert!(!picked(&arrow, 42, 43));
        arrow.style.direction = Direction::Both;
        assert!(alpha(&rendered(&arrow), 42, 43) > 0);
        assert!(picked(&arrow, 42, 43));
        arrow.style.tip = Tip::Open;
        assert_eq!(alpha(&rendered(&arrow), 85, 43), 0);
        assert!(!picked(&arrow, 85, 43));
        assert!(picked(&arrow, 90, 41));
    }

    #[test]
    fn region_hollows_fill_and_rounded_corners_match_their_pixels() {
        let mut region = object(Tool::RegionOutline, &[[20., 20.], [120., 100.]]);
        assert_eq!(alpha(&rendered(&region), 70, 60), 0);
        assert!(!picked(&region, 70, 60));
        assert!(picked(&region, 20, 60));
        region.style.fill = true;
        let image = rendered(&region);
        assert!(alpha(&image, 70, 60) > 0);
        assert!(alpha(&image, 70, 60) < alpha(&image, 20, 60));
        assert!(picked(&region, 70, 60));
        region.style.shape = Shape::Ellipse;
        assert_eq!(alpha(&rendered(&region), 21, 21), 0);
        assert!(!picked(&region, 21, 21));
        region.style.fill = false;
        assert_eq!(alpha(&rendered(&region), 70, 60), 0);
        assert!(!picked(&region, 70, 60));
        assert!(picked(&region, 20, 60));
        region.tool = Tool::RegionFill;
        assert_eq!(alpha(&rendered(&region), 70, 60), 128);
        region.style.shape = Shape::Rectangle;
        region.style.radius = 512;
        assert!(!picked(&region, 21, 21));
        region.style.radius = 40;
        let bounded = rendered(&region);
        region.style.radius = 512;
        assert_eq!(rendered(&region), bounded);
    }

    #[test]
    fn dashed_gaps_remain_selectable_for_each_stroked_tool() {
        for tool in [Tool::Arrow, Tool::Pen, Tool::Highlight, Tool::RegionOutline] {
            let mut annotation = object(tool, &[[15., 40.], [145., 40.]]);
            if tool == Tool::RegionOutline {
                annotation.points[1].y = 90.;
            }
            annotation.style.direction = Direction::Line;
            annotation.style.dashed = true;
            let image = rendered(&annotation);
            let gaps: Vec<_> = (25..135).filter(|x| alpha(&image, *x, 40) == 0).collect();
            assert!(!gaps.is_empty(), "{tool:?}");
            assert!((25..135).any(|x| alpha(&image, x, 40) > 0));
            for x in gaps {
                assert!(picked(&annotation, x, 40), "{tool:?} gap {x}");
            }
        }
    }

    #[test]
    fn round_square_soft_and_single_point_brushes_have_distinct_pixels() {
        let mut pen = object(Tool::Pen, &[[60., 60.]]);
        pen.style.width = 20.;
        let round = rendered(&pen);
        assert_eq!(alpha(&round, 51, 51), 0);
        assert!(!picked(&pen, 51, 51));
        pen.style.brush = Brush::Square;
        let square = rendered(&pen);
        assert_eq!(alpha(&square, 51, 51), 128);
        assert!(picked(&pen, 51, 51));
        pen.style.soft = true;
        let soft = rendered(&pen);
        assert_ne!(soft, square);
        assert!(alpha(&soft, 48, 60) > 0);
        assert!(picked(&pen, 48, 60));
        pen.style.dashed = true;
        assert_eq!(rendered(&pen), soft);
        pen.points.push(Point::new(130., 60.));
        pen.style.dashed = false;
        let soft_line = rendered(&pen);
        pen.style.dashed = true;
        assert_eq!(rendered(&pen), soft_line);
        pen.style.soft = false;
        assert_ne!(rendered(&pen), soft_line);
    }

    #[test]
    fn overlapping_segments_and_heads_apply_opacity_only_once() {
        for tool in [Tool::Arrow, Tool::Pen, Tool::Highlight] {
            let mut annotation = object(tool, &[[20., 60.], [120., 60.], [20., 60.], [120., 60.]]);
            let expected = if tool == Tool::Highlight { 80 } else { 128 };
            let image = rendered(&annotation);
            assert_eq!(alpha(&image, 60, 60), expected);
            assert!(image.rgba.chunks_exact(4).all(|pixel| pixel[3] <= expected));
            annotation.style.opacity = Some(43);
            assert_eq!(alpha(&rendered(&annotation), 60, 60), 43);
        }
    }

    #[test]
    fn clipped_strokes_match_a_crop_of_full_vector_pixels() {
        let mut annotation = object(Tool::Pen, &[[3., 50.], [150., 65.]]);
        annotation.style.soft = true;
        let full = rendered(&annotation);
        let mut cropped = ImageData {
            width: 70,
            height: 90,
            rgba: vec![0; 70 * 90 * 4],
        };
        let mut translated = annotation.clone();
        for point in &mut translated.points {
            point.x -= 40.;
        }
        paint(&mut cropped, &translated).unwrap();
        for y in 0..90usize {
            assert_eq!(
                &cropped.rgba[y * 70 * 4..(y + 1) * 70 * 4],
                &full.rgba[(y * 160 + 40) * 4..(y * 160 + 110) * 4]
            );
        }
    }
}
