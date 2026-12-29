use serde::{Deserialize, Serialize};

mod filter;
pub(crate) mod glyphs;
mod vector;

const HISTORY_LIMIT: usize = 64;
pub(crate) const MAX_IMAGE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl ImageData {
    pub fn validate(&self) -> Result<(), String> {
        let bytes = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "Image dimensions overflow".to_owned())?;
        if self.width == 0
            || self.height == 0
            || bytes > MAX_IMAGE_BYTES
            || bytes != self.rgba.len()
        {
            return Err("Invalid screenshot pixel buffer".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn from_points(a: Point, b: Point) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            width: (a.x - b.x).abs(),
            height: (a.y - b.y).abs(),
        }
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x <= self.x + self.width && p.y <= self.y + self.height
    }
    pub fn expanded(self, amount: f32) -> Self {
        Self {
            x: self.x - amount,
            y: self.y - amount,
            width: self.width + amount * 2.,
            height: self.height + amount * 2.,
        }
    }
    pub fn clipped(self, width: u32, height: u32) -> Self {
        let x = self.x.clamp(0., width as f32);
        let y = self.y.clamp(0., height as f32);
        Self {
            x,
            y,
            width: (self.x + self.width).clamp(x, width as f32) - x,
            height: (self.y + self.height).clamp(y, height as f32) - y,
        }
    }
    fn finite(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.
            && self.height >= 0.
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    Arrow,
    RegionOutline,
    RegionFill,
    Mosaic,
    Pen,
    Highlight,
    Text,
    Number,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Line,
    #[default]
    Forward,
    Both,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tip {
    #[default]
    Solid,
    Open,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Rectangle,
    Ellipse,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Brush {
    #[default]
    Round,
    Square,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mask {
    #[default]
    Rectangle,
    Stroke,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Filter {
    #[default]
    Pixelate,
    Blur,
}

fn default_brush_size() -> u32 {
    32
}
fn first_number() -> u32 {
    1
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub color: [u8; 4],
    pub width: f32,
    pub font_size: f32,
    pub mosaic_size: u32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub direction: Direction,
    #[serde(default)]
    pub tip: Tip,
    #[serde(default)]
    pub shape: Shape,
    #[serde(default)]
    pub radius: u32,
    #[serde(default)]
    pub fill: bool,
    #[serde(default)]
    pub dashed: bool,
    #[serde(default)]
    pub opacity: Option<u8>,
    #[serde(default)]
    pub brush: Brush,
    #[serde(default)]
    pub soft: bool,
    #[serde(default)]
    pub mask: Mask,
    #[serde(default)]
    pub filter: Filter,
    #[serde(default = "default_brush_size")]
    pub brush_size: u32,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub outline: Option<[u8; 4]>,
    #[serde(default)]
    pub background: Option<[u8; 4]>,
    #[serde(default)]
    pub letters: bool,
    #[serde(default)]
    pub hollow: bool,
    #[serde(default = "first_number")]
    pub start: u32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: [227, 71, 76, 255],
            width: 3.,
            font_size: 24.,
            mosaic_size: 12,
            font_family: String::new(),
            bold: false,
            direction: Direction::Forward,
            tip: Tip::Solid,
            shape: Shape::Rectangle,
            radius: 0,
            fill: false,
            dashed: false,
            opacity: None,
            brush: Brush::Round,
            soft: false,
            mask: Mask::Rectangle,
            filter: Filter::Pixelate,
            brush_size: default_brush_size(),
            italic: false,
            underline: false,
            outline: None,
            background: None,
            letters: false,
            hollow: false,
            start: first_number(),
        }
    }
}

impl Style {
    pub fn ink(&self, tool: Tool) -> [u8; 4] {
        let mut color = self.color;
        color[3] = self.opacity.unwrap_or_else(|| {
            if tool == Tool::Highlight {
                color[3].min(80)
            } else {
                color[3]
            }
        });
        color
    }
    pub fn valid_parameters(&self) -> bool {
        (1..=512).contains(&self.brush_size)
            && self.radius <= 512
            && (1..=9999).contains(&self.start)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub tool: Tool,
    pub points: Vec<Point>,
    pub text: String,
    pub style: Style,
    pub number: u32,
}

impl Annotation {
    pub fn new(tool: Tool, point: Point, style: Style) -> Self {
        Self {
            id: 0,
            tool,
            points: vec![point],
            text: String::new(),
            style,
            number: 1,
        }
    }
    pub fn bounds(&self) -> Rect {
        let Some(first) = self.points.first().copied() else {
            return Rect::default();
        };
        if self.tool == Tool::Mosaic && self.style.mask == Mask::Stroke {
            let mut min = first;
            let mut max = first;
            for p in &self.points {
                min.x = min.x.min(p.x);
                min.y = min.y.min(p.y);
                max.x = max.x.max(p.x);
                max.y = max.y.max(p.y);
            }
            return Rect::from_points(min, max).expanded(self.style.brush_size as f32 / 2.);
        }
        if self.tool == Tool::Text {
            let width = self
                .text
                .lines()
                .map(|line| {
                    line.chars()
                        .map(|c| if c.is_ascii() { 0.7 } else { 1.05 })
                        .sum::<f32>()
                })
                .fold(0., f32::max);
            return Rect {
                x: first.x,
                y: first.y,
                width: width.max(1.) * self.style.font_size,
                height: self.text.lines().count().max(1) as f32 * self.style.font_size * 1.4,
            };
        }
        if self.tool == Tool::Number {
            return Rect {
                x: first.x - self.style.font_size * 0.7,
                y: first.y - self.style.font_size * 0.7,
                width: self.style.font_size * 1.4,
                height: self.style.font_size * 1.4,
            };
        }
        let (mut min, mut max) = (first, first);
        for p in &self.points {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        }
        Rect::from_points(min, max).expanded(if self.tool == Tool::Arrow {
            (self.style.width * 2.).max(5.)
        } else {
            self.style.width.max(1.) / 2.
        })
    }
    pub(crate) fn style_bounds(&self) -> Result<Rect, String> {
        if self.tool != Tool::Text {
            return Ok(self.paint_bounds());
        }
        // Native glyph metrics can be wider than the approximate selection box.
        let text = glyphs::text(&self.text, &self.style)?;
        Ok(Rect {
            x: self.points[0].x.round(),
            y: self.points[0].y.round(),
            width: text.width as f32,
            height: text.height as f32,
        }
        .expanded(1.))
    }
    fn paint_bounds(&self) -> Rect {
        if self.tool == Tool::Mosaic {
            return filter::bounds(self);
        }
        self.bounds().expanded((self.style.width * 5.).max(12.))
    }

    pub(crate) fn preview_patch(
        &self,
        bgra: &[u8],
        width: u32,
        height: u32,
        origin: Point,
    ) -> Result<Option<(Point, ImageData)>, String> {
        self.validate()?;
        let bounds = self.style_bounds()?;
        let area = Rect {
            x: bounds.x - origin.x,
            y: bounds.y - origin.y,
            ..bounds
        }
        .clipped(width, height);
        let left = area.x.floor() as u32;
        let top = area.y.floor() as u32;
        let right = (area.x + area.width).ceil().min(width as f32) as u32;
        let bottom = (area.y + area.height).ceil().min(height as f32) as u32;
        if right <= left || bottom <= top {
            return Ok(None);
        }
        let mut rgba = Vec::with_capacity(((right - left) * (bottom - top) * 4) as usize);
        for row in top..bottom {
            let start = ((row * width + left) * 4) as usize;
            rgba.extend_from_slice(&bgra[start..start + ((right - left) * 4) as usize]);
        }
        swap_red_blue(&mut rgba);
        let mut patch = ImageData {
            width: right - left,
            height: bottom - top,
            rgba,
        };
        let mut draft = self.clone();
        for point in &mut draft.points {
            point.x -= origin.x + left as f32;
            point.y -= origin.y + top as f32;
        }
        render_object(&mut patch, &draft)?;
        Ok(Some((Point::new(left as f32, top as f32), patch)))
    }

    fn validate(&self) -> Result<(), String> {
        if self.points.is_empty()
            || self.points.len() > 1_000_000
            || self
                .points
                .iter()
                .any(|p| !p.finite() || p.x.abs() > 1_000_000. || p.y.abs() > 1_000_000.)
            || !self.style.valid_parameters()
            || !self.style.width.is_finite()
            || !(0.5..=256.).contains(&self.style.width)
            || !self.style.font_size.is_finite()
            || !(4. ..=512.).contains(&self.style.font_size)
            || !(2..=256).contains(&self.style.mosaic_size)
            || self.text.len() > 1_048_576
            || self.style.font_family.len() > 128
            || self.style.font_family.contains('\0')
        {
            return Err("Invalid annotation data".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Revision {
    selection: Rect,
    objects: Vec<Annotation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Document<S = std::sync::Arc<ImageData>> {
    pub source: S,
    pub selection: Rect,
    pub objects: Vec<Annotation>,
    #[serde(default)]
    undo: Vec<Revision>,
    #[serde(default)]
    redo: Vec<Revision>,
    #[serde(default = "first_id")]
    next_id: u64,
}

impl<S> Document<S> {
    pub(crate) fn with_source(self, source: std::sync::Arc<ImageData>) -> Document {
        Document {
            source,
            selection: self.selection,
            objects: self.objects,
            undo: self.undo,
            redo: self.redo,
            next_id: self.next_id,
        }
    }

    pub(crate) fn pin_edits(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        struct Edits<'a> {
            selection: Rect,
            objects: &'a [Annotation],
            undo: &'a [Revision],
            redo: &'a [Revision],
            next_id: u64,
        }
        Edits {
            selection: self.selection,
            objects: &self.objects,
            undo: &self.undo,
            redo: &self.redo,
            next_id: self.next_id,
        }
    }
}

fn first_id() -> u64 {
    1
}

impl Document {
    pub fn new(source: impl Into<std::sync::Arc<ImageData>>) -> Result<Self, String> {
        let source = source.into();
        source.validate()?;
        let selection = Rect {
            x: 0.,
            y: 0.,
            width: source.width as f32,
            height: source.height as f32,
        };
        Ok(Self {
            source,
            selection,
            objects: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
        })
    }
    pub fn validate(&self) -> Result<(), String> {
        self.source.validate()?;
        if !self.selection.finite()
            || self.objects.len() > 100_000
            || self.undo.len() > HISTORY_LIMIT
            || self.redo.len() > HISTORY_LIMIT
        {
            return Err("Invalid editable screenshot document".into());
        }
        let mut ids = std::collections::HashSet::with_capacity(self.objects.len());
        if self
            .objects
            .iter()
            .any(|object| object.id == 0 || !ids.insert(object.id))
            || self
                .undo
                .iter()
                .chain(&self.redo)
                .any(|revision| !revision.selection.finite())
        {
            return Err("Invalid annotation identifiers or selection history".into());
        }
        for object in self
            .objects
            .iter()
            .chain(self.undo.iter().chain(&self.redo).flat_map(|r| &r.objects))
        {
            object.validate()?;
        }
        Ok(())
    }
    fn revision(&self) -> Revision {
        Revision {
            selection: self.selection,
            objects: self.objects.clone(),
        }
    }
    pub fn checkpoint(&mut self) {
        self.undo.push(self.revision());
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn add(&mut self, mut annotation: Annotation) -> u64 {
        self.checkpoint();
        let id = self.next_id.max(
            self.objects
                .iter()
                .map(|a| a.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1),
        );
        self.next_id = id.saturating_add(1);
        annotation.id = id;
        self.objects.push(annotation);
        id
    }
    pub fn update(&mut self, id: u64, change: impl FnOnce(&mut Annotation)) -> bool {
        let Some(index) = self.objects.iter().position(|a| a.id == id) else {
            return false;
        };
        let before = self.objects[index].clone();
        let mut changed = before.clone();
        change(&mut changed);
        changed.id = id;
        if changed == before {
            return false;
        }
        self.checkpoint();
        self.objects[index] = changed;
        true
    }
    pub fn remove(&mut self, id: u64) -> bool {
        let Some(index) = self.objects.iter().position(|a| a.id == id) else {
            return false;
        };
        self.checkpoint();
        self.objects.remove(index);
        true
    }
    #[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
    pub(crate) fn move_object(&mut self, id: u64, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        self.update(id, |a| {
            for p in &mut a.points {
                p.x += dx;
                p.y += dy;
            }
        })
    }
    pub fn set_selection(&mut self, selection: Rect) {
        if !selection.finite() {
            return;
        }
        let selection = selection.clipped(self.source.width, self.source.height);
        if self.selection != selection {
            self.checkpoint();
            self.selection = selection;
        }
    }
    pub fn undo(&mut self) -> bool {
        let Some(revision) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.revision());
        self.selection = revision.selection;
        self.objects = revision.objects;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(revision) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.revision());
        self.selection = revision.selection;
        self.objects = revision.objects;
        true
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn hit_test(&self, point: Point, tolerance: f32) -> Option<u64> {
        self.objects
            .iter()
            .rev()
            .find(|a| match a.tool {
                Tool::Mosaic => filter::hit(a, point, tolerance),
                Tool::Text => a
                    .style_bounds()
                    .unwrap_or_else(|_| a.bounds())
                    .expanded(tolerance)
                    .contains(point),
                Tool::Number => distance(point, a.points[0]) <= a.style.font_size * 0.7 + tolerance,
                _ => {
                    a.paint_bounds().expanded(tolerance).contains(point)
                        && vector::hit(a, point, tolerance)
                }
            })
            .map(|a| a.id)
    }
    pub fn render_full(&self) -> Result<ImageData, String> {
        self.render_with_underlay(true, |_, _| {})
    }
    pub fn cropped_for_pin(&self) -> Result<Self, String> {
        self.validate()?;
        let r = self
            .selection
            .clipped(self.source.width, self.source.height);
        let x = r.x.floor() as u32;
        let y = r.y.floor() as u32;
        let right = (r.x + r.width).ceil().min(self.source.width as f32) as u32;
        let bottom = (r.y + r.height).ceil().min(self.source.height as f32) as u32;
        if right <= x || bottom <= y {
            return Err("Select an area before pinning".into());
        }
        let width = right - x;
        let height = bottom - y;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for row in y..bottom {
            let start = (row as usize * self.source.width as usize + x as usize) * 4;
            rgba.extend_from_slice(&self.source.rgba[start..start + width as usize * 4]);
        }
        let shift = |objects: &mut Vec<Annotation>| {
            for object in objects {
                for p in &mut object.points {
                    p.x -= x as f32;
                    p.y -= y as f32;
                }
            }
        };
        let shift_rect = |r: Rect| {
            Rect {
                x: r.x - x as f32,
                y: r.y - y as f32,
                ..r
            }
            .clipped(width, height)
        };
        let mut document = Self {
            source: std::sync::Arc::new(ImageData {
                width,
                height,
                rgba,
            }),
            selection: shift_rect(self.selection),
            objects: self.objects.clone(),
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            next_id: self.next_id,
        };
        shift(&mut document.objects);
        for revision in document.undo.iter_mut().chain(&mut document.redo) {
            shift(&mut revision.objects);
            revision.selection = shift_rect(revision.selection);
        }
        Ok(document)
    }
    pub fn render(&self) -> Result<ImageData, String> {
        self.render_with_underlay(false, |_, _| {})
    }
    pub(crate) fn render_with_underlay(
        &self,
        full: bool,
        paint: impl FnOnce(&mut ImageData, bool),
    ) -> Result<ImageData, String> {
        self.validate()?;
        if !full && self.objects.is_empty() {
            let mut image = self.crop(&self.source)?;
            paint(&mut image, true);
            return Ok(image);
        }
        let mut image = self.source.as_ref().clone();
        paint(&mut image, false);
        for object in &self.objects {
            render_object(&mut image, object)?;
        }
        if full
            || self.selection
                == (Rect {
                    x: 0.,
                    y: 0.,
                    width: image.width as f32,
                    height: image.height as f32,
                })
        {
            return Ok(image);
        }
        self.crop(&image)
    }
    /// Recompose from the source, including entire mosaic grids and subsequent occlusions.
    pub(crate) fn style_patch(
        &self,
        id: u64,
        before: Rect,
        paint: impl FnOnce(&mut ImageData, Point),
    ) -> Result<Option<(Point, ImageData)>, String> {
        self.validate()?;
        let Some(target) = self.objects.iter().find(|a| a.id == id) else {
            return Ok(None);
        };
        let union = |a: Rect, b: Rect| {
            Rect::from_points(
                Point::new(a.x.min(b.x), a.y.min(b.y)),
                Point::new(
                    (a.x + a.width).max(b.x + b.width),
                    (a.y + a.height).max(b.y + b.height),
                ),
            )
        };
        let mut area = union(before, target.style_bounds()?);
        // Include overlapping chains even when the outermost block was drawn first.
        let mut grids: Vec<_> = self
            .objects
            .iter()
            .filter(|a| a.tool == Tool::Mosaic)
            .map(Annotation::paint_bounds)
            .collect();
        while let Some(i) = grids.iter().position(|b| {
            b.x < area.x + area.width
                && b.y < area.y + area.height
                && b.x + b.width > area.x
                && b.y + b.height > area.y
        }) {
            area = union(area, grids.swap_remove(i));
        }
        let area = area.clipped(self.source.width, self.source.height);
        if area.width <= 0. || area.height <= 0. {
            return Ok(None);
        }
        let origin = Point::new(area.x.floor(), area.y.floor());
        let mut image = Self::crop_area(&self.source, area)?;
        paint(&mut image, origin);
        for object in &self.objects {
            let mut local = object.clone();
            for p in &mut local.points {
                p.x -= origin.x;
                p.y -= origin.y;
            }
            render_object(&mut image, &local)?;
        }
        Ok(Some((origin, image)))
    }
    fn crop(&self, full: &ImageData) -> Result<ImageData, String> {
        Self::crop_area(full, self.selection)
    }
    fn crop_area(full: &ImageData, selection: Rect) -> Result<ImageData, String> {
        let r = selection.clipped(full.width, full.height);
        let x = r.x.floor() as u32;
        let y = r.y.floor() as u32;
        let right = (r.x + r.width).ceil().min(full.width as f32) as u32;
        let bottom = (r.y + r.height).ceil().min(full.height as f32) as u32;
        if right <= x || bottom <= y {
            return Err("Select an area before copying or saving".into());
        }
        let mut rgba = Vec::with_capacity((right - x) as usize * (bottom - y) as usize * 4);
        for row in y..bottom {
            let start = (row as usize * full.width as usize + x as usize) * 4;
            rgba.extend_from_slice(&full.rgba[start..start + (right - x) as usize * 4]);
        }
        Ok(ImageData {
            width: right - x,
            height: bottom - y,
            rgba,
        })
    }
}

pub(crate) fn swap_red_blue(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *pixel;
        *pixel = [blue, green, red, alpha];
    }
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}
fn segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let denominator = dx * dx + dy * dy;
    if denominator < f32::EPSILON {
        return distance(p, a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / denominator).clamp(0., 1.);
    distance(p, Point::new(a.x + t * dx, a.y + t * dy))
}

fn render_object(image: &mut ImageData, object: &Annotation) -> Result<(), String> {
    match object.tool {
        Tool::Mosaic => filter::paint(image, object),
        Tool::Text => {
            let text = glyphs::text(&object.text, &object.style)?;
            blit(
                image,
                &text,
                object.points[0].x.round() as i32,
                object.points[0].y.round() as i32,
            );
            Ok(())
        }
        Tool::Number => glyphs::paint_number(image, object),
        _ => vector::paint(image, object),
    }
}

fn blend(destination: &mut [u8], source: [u8; 4]) {
    let sa = u32::from(source[3]);
    if sa == 255 {
        destination.copy_from_slice(&source);
        return;
    }
    let da = u32::from(destination[3]);
    let alpha = sa * 255 + da * (255 - sa);
    if alpha == 0 {
        return;
    }
    for i in 0..3 {
        destination[i] = ((u32::from(source[i]) * sa * 255
            + u32::from(destination[i]) * da * (255 - sa)
            + alpha / 2)
            / alpha) as u8;
    }
    destination[3] = ((alpha + 127) / 255) as u8;
}

fn blit(image: &mut ImageData, overlay: &ImageData, x: i32, y: i32) {
    for row in 0..overlay.height {
        for column in 0..overlay.width {
            let tx = i64::from(x) + i64::from(column);
            let ty = i64::from(y) + i64::from(row);
            if tx < 0 || ty < 0 || tx >= i64::from(image.width) || ty >= i64::from(image.height) {
                continue;
            }
            let source = ((row * overlay.width + column) * 4) as usize;
            let dest = (ty as usize * image.width as usize + tx as usize) * 4;
            blend(
                &mut image.rgba[dest..dest + 4],
                overlay.rgba[source..source + 4].try_into().unwrap(),
            );
        }
    }
}

fn mosaic(image: &mut ImageData, object: &Annotation) {
    let rect = Rect::from_points(object.points[0], *object.points.last().unwrap())
        .clipped(image.width, image.height);
    let left = rect.x.floor() as u32;
    let top = rect.y.floor() as u32;
    let right = (rect.x + rect.width).ceil().min(image.width as f32) as u32;
    let bottom = (rect.y + rect.height).ceil().min(image.height as f32) as u32;
    let block = object.style.mosaic_size.max(2);
    for by in (top..bottom).step_by(block as usize) {
        for bx in (left..right).step_by(block as usize) {
            let end_x = bx.saturating_add(block).min(right);
            let end_y = by.saturating_add(block).min(bottom);
            let mut sum = [0u64; 4];
            let count = u64::from(end_x - bx) * u64::from(end_y - by);
            for y in by..end_y {
                for x in bx..end_x {
                    let index = (y as usize * image.width as usize + x as usize) * 4;
                    for (channel, value) in sum.iter_mut().enumerate() {
                        *value += u64::from(image.rgba[index + channel]);
                    }
                }
            }
            let color = sum.map(|value| (value / count) as u8);
            for y in by..end_y {
                for x in bx..end_x {
                    let index = (y as usize * image.width as usize + x as usize) * 4;
                    image.rgba[index..index + 4].copy_from_slice(&color);
                }
            }
        }
    }
}

#[cfg(windows)]
fn raster_text(text: &str, style: &Style, color: [u8; 4]) -> Result<ImageData, String> {
    if text.is_empty() {
        return Ok(ImageData {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        });
    }
    let size = style.font_size;
    use windows::Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::Gdi::*,
    };
    struct Surface {
        dc: HDC,
        font: HFONT,
        bitmap: HBITMAP,
        old_font: HGDIOBJ,
        old_bitmap: HGDIOBJ,
    }
    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                if !self.old_font.is_invalid() {
                    SelectObject(self.dc, self.old_font);
                }
                if !self.old_bitmap.is_invalid() {
                    SelectObject(self.dc, self.old_bitmap);
                }
                if !self.font.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.font.0));
                }
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                }
                if !self.dc.is_invalid() {
                    let _ = DeleteDC(self.dc);
                }
            }
        }
    }
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err("Could not create text surface".into());
        }
        let mut surface = Surface {
            dc,
            font: HFONT::default(),
            bitmap: HBITMAP::default(),
            old_font: HGDIOBJ::default(),
            old_bitmap: HGDIOBJ::default(),
        };
        let family: Vec<u16> = if style.font_family.is_empty() {
            "Segoe UI"
        } else {
            &style.font_family
        }
        .encode_utf16()
        .chain(Some(0))
        .collect();
        surface.font = CreateFontW(
            -(size.round() as i32),
            0,
            0,
            0,
            if style.bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            windows::core::PCWSTR(family.as_ptr()),
        );
        if surface.font.is_invalid() {
            return Err("Could not create annotation font".into());
        }
        surface.old_font = SelectObject(dc, HGDIOBJ(surface.font.0));
        let mut utf16: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT::default();
        DrawTextW(
            dc,
            &mut utf16,
            &mut rect,
            DT_CALCRECT | DT_NOPREFIX | DT_LEFT,
        );
        let width = (rect.right - rect.left).max(1) as u32;
        let height = (rect.bottom - rect.top).max(size.ceil() as i32).max(1) as u32;
        if width > 32768
            || height > 32768
            || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_BYTES as u64
        {
            return Err("Text annotation is too large".into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        surface.bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| format!("Could not allocate text pixels: {e}"))?;
        if bits.is_null() {
            return Err("Text pixel allocation failed".into());
        }
        surface.old_bitmap = SelectObject(dc, HGDIOBJ(surface.bitmap.0));
        std::ptr::write_bytes(bits, 0, width as usize * height as usize * 4);
        SetBkColor(dc, COLORREF(0));
        SetTextColor(dc, COLORREF(0x00ffffff));
        rect = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        DrawTextW(dc, &mut utf16, &mut rect, DT_NOPREFIX | DT_LEFT);
        let _ = GdiFlush();
        let pixels =
            std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * height as usize * 4);
        let mut rgba = Vec::with_capacity(pixels.len());
        for pixel in pixels.chunks_exact(4) {
            let coverage = pixel[0].max(pixel[1]).max(pixel[2]);
            rgba.extend_from_slice(&[
                color[0],
                color[1],
                color[2],
                ((u16::from(coverage) * u16::from(color[3]) + 127) / 255) as u8,
            ]);
        }
        Ok(ImageData {
            width,
            height,
            rgba,
        })
    }
}

#[cfg(target_os = "macos")]
fn raster_text(text: &str, style: &Style, color: [u8; 4]) -> Result<ImageData, String> {
    mac_text::render(text, style, color)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn raster_text(_: &str, _: &Style, _: [u8; 4]) -> Result<ImageData, String> {
    Err("Annotation text rendering is supported on Windows and macOS".into())
}

#[cfg(target_os = "macos")]
mod mac_text {
    use super::{ImageData, MAX_IMAGE_BYTES, Style};
    use std::ffi::c_void;
    type Ref = *const c_void;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect {
        origin: CgPoint,
        size: CgSize,
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: Ref);
        fn CFStringCreateWithBytes(
            allocator: Ref,
            bytes: *const u8,
            count: isize,
            encoding: u32,
            external: bool,
        ) -> Ref;
        fn CFDictionaryCreate(
            allocator: Ref,
            keys: *const Ref,
            values: *const Ref,
            count: isize,
            key_callbacks: Ref,
            value_callbacks: Ref,
        ) -> Ref;
        fn CFAttributedStringCreate(allocator: Ref, string: Ref, attributes: Ref) -> Ref;
        static kCFBooleanTrue: Ref;
    }
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontCreateWithName(name: Ref, size: f64, matrix: Ref) -> Ref;
        fn CTFontCreateCopyWithSymbolicTraits(
            font: Ref,
            size: f64,
            matrix: Ref,
            value: u32,
            mask: u32,
        ) -> Ref;
        fn CTLineCreateWithAttributedString(string: Ref) -> Ref;
        fn CTLineGetTypographicBounds(
            line: Ref,
            ascent: *mut f64,
            descent: *mut f64,
            leading: *mut f64,
        ) -> f64;
        fn CTLineDraw(line: Ref, context: Ref);
        static kCTFontAttributeName: Ref;
        static kCTForegroundColorFromContextAttributeName: Ref;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceRGB() -> Ref;
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits: usize,
            stride: usize,
            space: Ref,
            bitmap: u32,
        ) -> Ref;
        fn CGContextSetRGBFillColor(context: Ref, red: f64, green: f64, blue: f64, alpha: f64);
        fn CGContextSetTextPosition(context: Ref, x: f64, y: f64);
        fn CGContextSetShouldAntialias(context: Ref, antialias: bool);
        fn CGContextClearRect(context: Ref, rect: CgRect);
    }
    struct Owned(Ref);
    impl Owned {
        fn checked(value: Ref) -> Result<Self, String> {
            if value.is_null() {
                Err("Could not allocate native annotation text".into())
            } else {
                Ok(Self(value))
            }
        }
    }
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.0);
            }
        }
    }
    unsafe fn string(text: &str) -> Result<Owned, String> {
        Owned::checked(unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                text.as_ptr(),
                text.len() as isize,
                0x08000100,
                false,
            )
        })
    }
    pub fn render(text: &str, style: &Style, color: [u8; 4]) -> Result<ImageData, String> {
        let font_size = style.font_size;
        unsafe {
            let family = string(if style.font_family.is_empty() {
                "Helvetica Neue"
            } else {
                &style.font_family
            })?;
            let base_font = Owned::checked(CTFontCreateWithName(
                family.0,
                f64::from(font_size),
                std::ptr::null(),
            ))?;
            let keys = [
                kCTFontAttributeName,
                kCTForegroundColorFromContextAttributeName,
            ];
            let font = if style.bold {
                Owned::checked(CTFontCreateCopyWithSymbolicTraits(
                    base_font.0,
                    0.,
                    std::ptr::null(),
                    2,
                    2,
                ))?
            } else {
                base_font
            };
            let values = [font.0, kCFBooleanTrue];
            let attributes = Owned::checked(CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                keys.len() as isize,
                std::ptr::null(),
                std::ptr::null(),
            ))?;
            let mut lines = Vec::new();
            let mut width = 1f64;
            let mut line_height = f64::from(font_size) * 1.4;
            let mut ascent = f64::from(font_size);
            for content in text.split('\n') {
                let content = string(content)?;
                let attributed = Owned::checked(CFAttributedStringCreate(
                    std::ptr::null(),
                    content.0,
                    attributes.0,
                ))?;
                let line = Owned::checked(CTLineCreateWithAttributedString(attributed.0))?;
                let (mut a, mut d, mut l) = (0., 0., 0.);
                width = width.max(CTLineGetTypographicBounds(line.0, &mut a, &mut d, &mut l));
                ascent = ascent.max(a);
                line_height = line_height.max(a + d + l);
                lines.push(line);
            }
            let width = width.ceil() as u32 + 2;
            let height = (line_height * lines.len().max(1) as f64).ceil() as u32 + 2;
            if width > 32768
                || height > 32768
                || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_BYTES as u64
            {
                return Err("Text annotation is too large".into());
            }
            let space = Owned::checked(CGColorSpaceCreateDeviceRGB())?;
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            let context = Owned::checked(CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width as usize,
                height as usize,
                8,
                width as usize * 4,
                space.0,
                0x4001,
            ))?;
            CGContextClearRect(
                context.0,
                CgRect {
                    origin: CgPoint { x: 0., y: 0. },
                    size: CgSize {
                        width: width as f64,
                        height: height as f64,
                    },
                },
            );
            CGContextSetRGBFillColor(context.0, 1., 1., 1., 1.);
            CGContextSetShouldAntialias(context.0, true);
            for (index, line) in lines.iter().enumerate() {
                CGContextSetTextPosition(
                    context.0,
                    0.,
                    height as f64 - ascent - index as f64 * line_height,
                );
                CTLineDraw(line.0, context.0);
            }
            drop(context);
            for pixel in pixels.chunks_exact_mut(4) {
                let coverage = pixel[3];
                pixel.copy_from_slice(&[
                    color[0],
                    color[1],
                    color[2],
                    ((u16::from(coverage) * u16::from(color[3]) + 127) / 255) as u8,
                ]);
            }
            Ok(ImageData {
                width,
                height,
                rgba: pixels,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, color: [u8; 4]) -> ImageData {
        ImageData {
            width,
            height,
            rgba: color.repeat(width as usize * height as usize),
        }
    }

    fn region(tool: Tool, from: Point, to: Point) -> Annotation {
        let mut object = Annotation::new(tool, from, Style::default());
        object.points.push(to);
        object
    }

    #[test]
    fn draft_patch_matches_committed_pixels_without_entering_history() {
        let mut source = image(380, 240, [0, 0, 0, 255]);
        for (i, px) in source.rgba.chunks_exact_mut(4).enumerate() {
            px[0] = i as u8;
            px[2] = (i / 380) as u8;
        }
        let mut doc = Document::new(source).unwrap();
        doc.add(region(
            Tool::RegionFill,
            Point::new(112., 94.),
            Point::new(167., 114.),
        ));
        doc.selection = Rect {
            x: 21.,
            y: 12.,
            width: 295.,
            height: 182.,
        };
        for mut target in [doc.clone(), doc.cropped_for_pin().unwrap()] {
            let mut base = target.render_full().unwrap();
            swap_red_blue(&mut base.rgba);
            for tool in [
                Tool::Arrow,
                Tool::RegionOutline,
                Tool::RegionFill,
                Tool::Mosaic,
                Tool::Pen,
                Tool::Highlight,
            ] {
                let draft = region(tool, Point::new(85.5, 81.5), Point::new(189.5, 137.5));
                assert_eq!(draft.id, 0);
                let (at, patch) = draft
                    .preview_patch(&base.rgba, base.width, base.height, Point::default())
                    .unwrap()
                    .unwrap();
                assert!(patch.width < base.width && patch.height < base.height);
                let mut actual = base.clone();
                swap_red_blue(&mut actual.rgba);
                for (row, bytes) in patch
                    .rgba
                    .chunks_exact(patch.width as usize * 4)
                    .enumerate()
                {
                    let i = ((row + at.y as usize) * base.width as usize + at.x as usize) * 4;
                    actual.rgba[i..i + bytes.len()].copy_from_slice(bytes);
                }
                assert_ne!(actual.rgba, target.render_full().unwrap().rgba);
                target.objects.push(draft.clone());
                assert!(target.validate().is_err());
                target.objects.pop();
                target.add(draft);
                assert!(actual == target.render_full().unwrap(), "{tool:?}");
                assert!(target.undo());
                assert_eq!(target.objects.len(), 1);
            }
        }
    }

    #[test]
    fn edit_move_delete_and_history_keep_original_pixels() {
        let source = image(40, 30, [20, 30, 40, 255]);
        let mut document = Document::new(source.clone()).unwrap();
        let id = document.add(region(
            Tool::Arrow,
            Point::new(2., 3.),
            Point::new(20., 15.),
        ));
        assert_eq!(document.hit_test(Point::new(11., 9.), 2.), Some(id));
        assert!(document.move_object(id, 5., 2.));
        assert_eq!(document.objects[0].points[0], Point::new(7., 5.));
        assert!(document.undo());
        assert_eq!(document.objects[0].points[0], Point::new(2., 3.));
        assert!(document.redo());
        assert!(document.remove(id));
        assert!(document.objects.is_empty());
        assert!(document.undo());
        assert_eq!(document.objects[0].id, id);
        assert_ne!(document.render_full().unwrap(), source);
        assert_eq!(*document.source, source);
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&document).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.objects, document.objects);
        assert_eq!(restored.render().unwrap(), document.render().unwrap());
    }

    #[test]
    fn mosaic_changes_export_and_undo_restores_detail() {
        let mut source = image(8, 4, [0, 0, 0, 255]);
        for y in 0..4usize {
            for x in 0..8usize {
                source.rgba[(y * 8 + x) * 4] = (x * 20 + y * 3) as u8;
            }
        }
        let mut document = Document::new(source.clone()).unwrap();
        let mut object = region(Tool::Mosaic, Point::new(2., 0.), Point::new(6., 4.));
        object.style.mosaic_size = 2;
        document.add(object);
        let result = document.render().unwrap();
        assert_eq!(&result.rgba[0..8], &source.rgba[0..8]);
        assert_eq!(&result.rgba[8..12], &result.rgba[12..16]);
        assert_eq!(&result.rgba[8..12], &result.rgba[40..44]);
        assert_ne!(&result.rgba[8..12], &source.rgba[8..12]);
        assert!(document.undo());
        assert_eq!(document.render().unwrap(), source);
    }

    #[test]
    fn crop_clips_to_source_and_exports_correct_rows() {
        let mut source = image(5, 4, [0, 0, 0, 255]);
        source.rgba[(2 * 5 + 3) * 4] = 100;
        let mut document = Document::new(source).unwrap();
        document.set_selection(Rect {
            x: 3.,
            y: 2.,
            width: 100.,
            height: 100.,
        });
        let result = document.render().unwrap();
        assert_eq!((result.width, result.height), (2, 2));
        assert_eq!(result.rgba[0], 100);
        document.set_selection(Rect::default());
        assert!(document.render().is_err());
    }
    #[test]
    fn pin_crops_original_pixels_and_keeps_existing_object_edits_and_history() {
        let mut doc = Document::new(image(80, 60, [244, 244, 244, 255])).unwrap();
        doc.set_selection(Rect {
            x: 20.,
            y: 10.,
            width: 40.,
            height: 30.,
        });
        let id = doc.add(region(
            Tool::Arrow,
            Point::new(24., 14.),
            Point::new(50., 30.),
        ));
        let before = doc.render().unwrap();
        let mut pin = doc.cropped_for_pin().unwrap();
        assert_eq!((pin.source.width, pin.source.height), (40, 30));
        assert_eq!(pin.render().unwrap(), before);
        assert_eq!(pin.objects[0].points[0], Point::new(4., 4.));
        pin.move_object(id, 2., 2.);
        assert!(pin.undo());
        assert_eq!(pin.render().unwrap(), before);
        assert!(pin.undo());
        assert!(pin.objects.is_empty());
        assert!(pin.redo());
        assert_eq!(pin.render().unwrap(), before);
        assert_eq!(doc.source.width, 80);
        assert_eq!(doc.objects[0].points[0], Point::new(24., 14.));
    }

    #[test]
    fn style_preview_matches_full_output_when_shrinking_below_occlusions() {
        for tool in [
            Tool::Arrow,
            Tool::Pen,
            Tool::Highlight,
            Tool::RegionOutline,
            Tool::Mosaic,
            Tool::Number,
            Tool::Text,
        ] {
            let mut doc = Document::new(image(600, 320, [212, 229, 255, 255])).unwrap();
            let mut obj = region(tool, Point::new(140., 105.), Point::new(238., 172.));
            obj.text = "Wide W".into();
            obj.style.width = 7.;
            obj.style.font_size = 28.;
            let id = doc.add(obj);
            doc.add(region(
                Tool::Mosaic,
                Point::new(165., 90.),
                Point::new(267., 152.),
            ));
            doc.add(region(
                Tool::RegionFill,
                Point::new(143., 106.),
                Point::new(151., 131.),
            ));
            let mut preview = doc.render_full().unwrap();
            let old = doc.objects[0].style_bounds().unwrap();
            doc.update(id, |a| {
                a.style.width = 2.;
                a.style.font_size = 17.;
                a.style.mosaic_size = 3;
            });
            let (origin, patch) = doc.style_patch(id, old, |_, _| {}).unwrap().unwrap();
            assert!(patch.width * patch.height < preview.width * preview.height / 2);
            blit(&mut preview, &patch, origin.x as i32, origin.y as i32);
            let expected = doc.render_full().unwrap();
            assert!(
                preview.rgba == expected.rgba,
                "{tool:?} first mismatch {:?}",
                preview
                    .rgba
                    .iter()
                    .zip(&expected.rgba)
                    .position(|(a, b)| a != b)
            );
        }
    }

    #[test]
    fn highlight_preserves_underlying_pixels_and_latest_object_wins_hit_test() {
        let mut document = Document::new(image(40, 30, [255, 255, 255, 255])).unwrap();
        let mut object = region(Tool::Highlight, Point::new(4., 15.), Point::new(30., 15.));
        object.style.width = 8.;
        object.style.color = [255, 220, 0, 255];
        let id = document.add(object.clone());
        let result = document.render().unwrap();
        let pixel = &result.rgba[(15 * 40 + 10) * 4..(15 * 40 + 10) * 4 + 4];
        assert_eq!(pixel[0], 255);
        assert!(pixel[2] > 150 && pixel[2] < 255);
        let last = document.add(object);
        assert_ne!(id, last);
        assert_eq!(document.hit_test(Point::new(10., 15.), 2.), Some(last));
    }

    #[test]
    fn invalid_restored_pixels_and_nonfinite_objects_are_rejected() {
        assert!(
            Document::new(ImageData {
                width: u32::MAX,
                height: u32::MAX,
                rgba: Vec::new()
            })
            .is_err()
        );
        let mut document = Document::new(image(8, 8, [0, 0, 0, 255])).unwrap();
        document.add(Annotation::new(
            Tool::Pen,
            Point::new(f32::NAN, 0.),
            Style::default(),
        ));
        assert!(document.render().is_err());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn native_text_exports_pixels_and_stays_editable() {
        let mut document = Document::new(image(320, 120, [255, 255, 255, 255])).unwrap();
        let mut text = Annotation::new(Tool::Text, Point::new(8., 8.), Style::default());
        text.text = "中文 Arrow 42".into();
        let id = document.add(text);
        let before = document.render().unwrap();
        assert_ne!(before, *document.source);
        document.update(id, |object| object.text = "修改后的文字".into());
        assert_ne!(document.render().unwrap(), before);
        assert!(document.undo());
        assert_eq!(document.render().unwrap(), before);
    }
}

#[cfg(test)]
mod output_checks {
    use super::*;
    #[test]
    fn megapixel_drafts_and_wheel_recomposition_match_final_pixels() {
        let mut image = ImageData {
            width: 2560,
            height: 1440,
            rgba: vec![255; 2560 * 1440 * 4],
        };
        for (i, p) in image.rgba.chunks_exact_mut(4).enumerate() {
            p[0] = (i % 217) as u8;
            p[1] = (i / 123) as u8;
        }
        let mut base = Document::new(image).unwrap();
        let mut pen = Annotation::new(
            Tool::Pen,
            Point::new(1080., 629.),
            Style {
                soft: true,
                brush: Brush::Square,
                width: 17.,
                ..Default::default()
            },
        );
        pen.points.push(Point::new(1331., 713.));
        base.add(pen);
        let first = base.render_full().unwrap();
        let mut bgra = first.rgba.clone();
        swap_red_blue(&mut bgra);
        for mask in [Mask::Stroke, Mask::Rectangle] {
            for filter in [Filter::Pixelate, Filter::Blur] {
                let mut doc = base.clone();
                let mut obj = Annotation::new(
                    Tool::Mosaic,
                    Point::new(1178., 612.),
                    Style {
                        filter,
                        mask,
                        brush_size: 28,
                        mosaic_size: 14,
                        ..Default::default()
                    },
                );
                obj.points.push(Point::new(1270., 679.));
                obj.points.push(Point::new(1423., 763.));
                let mut preview = first.clone();
                let (at, patch) = obj
                    .preview_patch(&bgra, first.width, first.height, Point::default())
                    .unwrap()
                    .unwrap();
                assert!(patch.width * patch.height < first.width * first.height / 20);
                blit(&mut preview, &patch, at.x as i32, at.y as i32);
                let old = obj.style_bounds().unwrap();
                let id = doc.add(obj);
                assert!(
                    doc.render_full().unwrap() == preview,
                    "draft {mask:?} {filter:?}"
                );
                doc.update(id, |a| a.style.mosaic_size = 8);
                let (at, patch) = doc.style_patch(id, old, |_, _| {}).unwrap().unwrap();
                assert!(patch.width * patch.height < first.width * first.height / 20);
                blit(&mut preview, &patch, at.x as i32, at.y as i32);
                assert!(
                    doc.render_full().unwrap() == preview,
                    "wheel {mask:?} {filter:?}"
                );
                if std::env::var_os("AMEOW_MEASURE_ANNOTATIONS").is_some() {
                    for round in 0..6 {
                        for full in [round % 2 == 0, round % 2 != 0] {
                            let started = std::time::Instant::now();
                            let mut pixels = if full {
                                doc.render_full().unwrap()
                            } else {
                                doc.style_patch(id, old, |_, _| {}).unwrap().unwrap().1
                            };
                            swap_red_blue(&mut pixels.rgba);
                            std::hint::black_box(&pixels);
                            println!(
                                "raster {mask:?} {filter:?} {round} {full} {}",
                                started.elapsed().as_micros()
                            );
                        }
                    }
                }
                println!(
                    "{mask:?} {filter:?} patch={}x{} source=2560x1440",
                    patch.width, patch.height
                );
            }
        }
    }
    #[test]
    fn legacy_document_with_history_keeps_tool_identity_and_full_filter_coverage() {
        let mut doc = Document::new(ImageData {
            width: 64,
            height: 40,
            rgba: (0..2560)
                .flat_map(|i| [(i % 239) as u8, 87, 127, 255])
                .collect(),
        })
        .unwrap();
        for tool in [Tool::Mosaic, Tool::Highlight] {
            let mut obj = Annotation::new(tool, Point::new(5., 4.), Style::default());
            obj.points.push(Point::new(32., 22.));
            doc.add(obj);
        }
        doc.undo();
        let mut raw = serde_json::to_value(&doc).unwrap();
        fn strip(x: &mut serde_json::Value) {
            match x {
                serde_json::Value::Object(obj) => {
                    if let Some(serde_json::Value::Object(st)) = obj.get_mut("style") {
                        st.retain(|k, _| {
                            matches!(
                                k.as_str(),
                                "color"
                                    | "width"
                                    | "font_size"
                                    | "mosaic_size"
                                    | "bold"
                                    | "font_family"
                            )
                        });
                    }
                    for child in obj.values_mut() {
                        strip(child);
                    }
                }
                serde_json::Value::Array(items) => {
                    for child in items {
                        strip(child)
                    }
                }
                _ => {}
            }
        }
        strip(&mut raw);
        let mut restored: Document = serde_json::from_value(raw).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.objects[0].style.mask, Mask::Rectangle);
        assert_eq!(doc.render().unwrap(), restored.render().unwrap());
        assert!(restored.redo());
        assert!(doc.redo());
        assert_eq!(restored.objects[1].style.ink(Tool::Highlight)[3], 80);
        assert_eq!(restored.render().unwrap(), doc.render().unwrap());
        assert!(restored.undo());
        assert_eq!(restored.objects[0].tool, Tool::Mosaic);
    }
}
