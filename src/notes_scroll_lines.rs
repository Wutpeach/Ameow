use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy)]
pub(super) struct Line {
    id: u64,
    pub(super) top: Pixels,
    height: Pixels,
    axis: Pixels,
    pub(super) scale: f32,
    pub(super) alpha: f32,
}

impl Line {
    pub(super) fn contains(self, id: u64, y: Pixels) -> bool {
        self.id == id && y >= self.top && y < self.top + self.height
    }

    pub(super) fn transform(self, p: Point<Pixels>) -> Point<Pixels> {
        let center = self.top + self.height / 2.;
        point(
            self.axis + (p.x - self.axis) * self.scale,
            center + (p.y - center) * self.scale,
        )
    }

    pub(super) fn untransform(self, p: Point<Pixels>) -> Point<Pixels> {
        // Rows keep their original vertical hit bands, including leading.
        point(self.axis + (p.x - self.axis) / self.scale, p.y)
    }
}

pub(super) struct TextLeaf {
    pub(super) id: u64,
    pub(super) base: usize,
    pub(super) index: usize,
    pub(super) owner: Entity<NotesWindow>,
    pub(super) child: Option<AnyElement>,
}

struct Row {
    line: Line,
    origin: Point<Pixels>,
    shaped: ShapedLine,
    selection: Option<(Pixels, Pixels)>,
    sigma: f32,
}

impl TextLeaf {
    fn rows(&self, window: &Window, cx: &App) -> Vec<Row> {
        let view = self.owner.read(cx);
        let Some(layout) = view.current_layout(window) else {
            return Vec::new();
        };
        let mask = window.content_mask().bounds;
        let band = px(84.).min(mask.size.height * 0.36);
        let strength = (-layout.scroll.y / px(16.)).clamp(0., 1.);
        let Some(geometry) = layout.geometry.get(&self.id) else {
            return Vec::new();
        };
        let bounds = geometry.bounds();
        if strength == 0.
            || band <= px(0.)
            || bounds.bottom() <= mask.top()
            || bounds.top() >= mask.top() + band
        {
            return Vec::new();
        }

        let block = &view.current.editor.state.doc.blocks[self.index];
        let range = self.base..self.base + geometry.len();
        if [view.current.editor.marked(), view.slash_range()]
            .into_iter()
            .flatten()
            .any(|active| active.start <= range.end && active.end >= range.start)
        {
            return Vec::new();
        }
        let selection = &view.current.editor.state.selection;
        let caret = (selection.anchor == selection.head
            && !view.selecting
            && view.focus.is_focused(window))
        .then(|| layout.document_caret(selection.head))
        .flatten()
        .filter(|(id, _, _)| *id == self.id)
        .map(|(_, position, _)| position.y);
        let height = geometry.line_height();
        if height <= px(0.) {
            return Vec::new();
        }
        let text: Cow<'_, str> = match block.content.as_slice() {
            [Inline::Text { text, .. }] => Cow::Borrowed(text),
            spans => Cow::Owned(
                spans
                    .iter()
                    .filter_map(|inline| match inline {
                        Inline::Text { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect(),
            ),
        };
        if text.len() != geometry.len() || text.contains('\n') {
            return Vec::new();
        }

        let mut top =
            bounds.top() + height * ((mask.top() - bounds.top()) / height).floor().max(0.);
        // The trailing edge of a row returns its exact wrap boundary. A caret
        // at that same byte belongs to the preceding row in GPUI geometry.
        let end_of_row = |row_top| {
            geometry.index_for_position(point(bounds.right() + px(1.), row_top + height / 2.))
        };
        let mut start = if top == bounds.top() {
            0
        } else {
            end_of_row(top - height)
        };
        let style = window.text_style();
        let mut font_size = style.font_size.to_pixels(window.rem_size());
        let mut font = style.font();
        if let BlockKind::Heading { level } = block.kind {
            font_size += px(if level == 1 { 5. } else { 2. });
            font.weight = FontWeight::SEMIBOLD;
        }
        let mut rows = Vec::new();
        while start < text.len() && top < mask.top() + band {
            let end = end_of_row(top);
            if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                return Vec::new();
            }
            let distance = ((top + height / 2. - mask.top()) / band).clamp(0., 1.);
            let progress =
                if caret.is_some_and(|y| y >= top && y < top + height) && top >= mask.top() {
                    0.
                } else {
                    (1. - distance) * strength
                };
            let scale = 1. - 0.075 * progress;
            let alpha = 1. - 0.93 * progress * progress;
            let blur_band = px(42.).min(band);
            let blur_progress = (1. - (top + height / 2. - mask.top()) / blur_band).clamp(0., 1.);
            let sigma = if progress == 0. {
                0.
            } else {
                2.15 * blur_progress * strength
            };
            let mut offset = 0;
            let runs: Vec<_> = block
                .content
                .iter()
                .filter_map(|inline| {
                    let from = offset;
                    offset += inline.len();
                    let len = offset.min(end).saturating_sub(from.max(start));
                    let Inline::Text { marks, .. } = inline else {
                        return None;
                    };
                    (len > 0).then(|| TextRun {
                        len,
                        font: Font {
                            weight: if marks.bold {
                                FontWeight::BOLD
                            } else {
                                font.weight
                            },
                            style: if marks.italic {
                                FontStyle::Italic
                            } else {
                                font.style
                            },
                            ..font.clone()
                        },
                        color: style.color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    })
                })
                .collect();
            let shaped = window.text_system().shape_line(
                text[start..end].to_owned().into(),
                font_size,
                &runs,
                None,
            );
            let line = Line {
                id: self.id,
                top,
                height,
                axis: mask.center().x,
                scale,
                alpha,
            };
            let selection = selection.range();
            let a = selection.start.max(self.base + start);
            let b = selection.end.min(self.base + end);
            rows.push(Row {
                line,
                origin: point(bounds.left(), top),
                selection: (a < b).then(|| {
                    (
                        shaped.x_for_index(a - self.base - start),
                        shaped.x_for_index(b - self.base - start),
                    )
                }),
                shaped,
                sigma,
            });
            top += height;
            start = end;
        }
        if rows.iter().all(|row| row.line.scale == 1.) {
            Vec::new()
        } else {
            rows
        }
    }
}

impl IntoElement for TextLeaf {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TextLeaf {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.child.take().unwrap();
        (child.request_layout(window, cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rows = self.rows(window, cx);
        let Some(last) = rows.last() else {
            child.paint(window, cx);
            return;
        };
        // The GPUI paragraph keeps wrapping and hit geometry. Replace only the visible rows at the top edge.
        let mask = window.content_mask().bounds;
        let below = Bounds::from_corners(
            point(mask.left(), last.line.top + last.line.height),
            mask.bottom_right(),
        );
        window.with_content_mask(Some(ContentMask { bounds: below }), |window| {
            child.paint(window, cx)
        });
        let palette = self.owner.read(cx).palette();
        for row in &rows {
            let line = row.line;
            if let Some((a, b)) = row.selection {
                let top = line.transform(row.origin + point(a.min(b), px(0.)));
                let bottom = line.transform(row.origin + point(a.max(b), line.height));
                window.paint_quad(fill(
                    Bounds::from_corners(top, bottom),
                    palette.blue.opacity(0.20 * line.alpha),
                ));
            }
            let blurred = self.owner.update(cx, |view, cx| {
                view.scroll_blur.image(
                    &row.shaped,
                    line.height,
                    row.sigma,
                    line.alpha,
                    palette,
                    window,
                    cx,
                )
            });
            if let Some((image, pad, size)) = blurred {
                let origin = line.transform(row.origin - point(pad, pad));
                let at = Bounds::new(
                    origin,
                    gpui::size(size.width * line.scale, size.height * line.scale),
                );
                let _ = window.paint_image(at, at, Corners::default(), image, 0, false);
                continue;
            }
            let baseline = (line.height + row.shaped.ascent - row.shaped.descent) / 2.;
            // Keep the atlas bounded while the actual glyph advances move continuously.
            let font_size = if line.scale == 1. {
                row.shaped.font_size
            } else {
                px((row.shaped.font_size.as_f32() * line.scale * 8.).round() / 8.)
            };
            for run in &row.shaped.runs {
                for glyph in &run.glyphs {
                    let at = line.transform(row.origin + glyph.position + point(px(0.), baseline));
                    if glyph.is_emoji {
                        let _ = window.paint_emoji(at, run.font_id, glyph.id, font_size);
                    } else {
                        let _ = window.paint_glyph(
                            at,
                            run.font_id,
                            glyph.id,
                            font_size,
                            palette.primary_text().opacity(line.alpha),
                        );
                    }
                }
            }
        }
        self.owner.update(cx, |view, _| {
            if let Some(layout) = &mut view.layout {
                layout.scroll_lines.extend(
                    rows.into_iter()
                        .map(|row| row.line)
                        .filter(|line| line.scale < 1.),
                );
            }
        });
    }
}

pub(super) fn paint_bottom(
    view: &NotesWindow,
    caret: Option<(Point<Pixels>, Pixels)>,
    window: &mut Window,
) {
    if view.selecting
        || view.current.editor.composing()
        || view.slash.is_some()
        || !view.current.editor.state.selection.range().is_empty()
    {
        return;
    }
    let remaining = view.scroll.max_offset().y + view.scroll.offset().y;
    let strength = (remaining / px(46.)).clamp(0., 1.);
    if strength == 0. {
        return;
    }
    let mask = window.content_mask().bounds;
    let band = px(112.).min(mask.size.height * 0.29);
    if band <= px(0.) {
        return;
    }

    let start = mask.bottom() - band;
    let mut protected = Vec::new();
    if let Some((at, height)) = caret.filter(|(at, h)| {
        view.focus.is_focused(window) && at.y + *h > start && at.y < mask.bottom()
    }) {
        protected.push((at.y - px(3.), at.y + height + px(4.)));
    }
    if let Some(layout) = view.current_layout(window) {
        for (block, (id, _, _)) in view
            .current
            .editor
            .state
            .doc
            .blocks
            .iter()
            .zip(&layout.leaves)
        {
            if block
                .content
                .iter()
                .any(|inline| matches!(inline, Inline::Image { .. }))
            {
                if let Some(geometry) = layout.geometry.get(id) {
                    let b = geometry.bounds();
                    if b.bottom() > start && b.top() < mask.bottom() {
                        protected.push((b.top(), b.bottom()));
                    }
                }
            }
        }
    }
    let (top, bottom) = chrome::notes_film_colors(view.night);
    let (top, bottom) = (Rgba::from(top), Rgba::from(bottom));
    let mut clear = vec![(start, mask.bottom())];
    for (a, b) in protected {
        clear = clear
            .into_iter()
            .flat_map(|(from, to)| {
                [(from, a.min(to)), (b.max(from), to)]
                    .into_iter()
                    .filter(|(a, b)| a < b)
            })
            .collect();
    }
    let blended = |y: Pixels, alpha: f32| {
        let t = (y / window.viewport_size().height).clamp(0., 1.);
        let tint = (1. - t / 0.55).max(0.) * if view.night { 0.0049 } else { 0.07 };
        let sheen = Rgba::from(rgb(0xedf2f9));
        let mix = |a, b, c| (a + (b - a) * t) * (1. - tint) + c * tint;
        Hsla::from(Rgba {
            r: mix(top.r, bottom.r, sheen.r),
            g: mix(top.g, bottom.g, sheen.g),
            b: mix(top.b, bottom.b, sheen.b),
            a: alpha,
        })
    };
    let mut patches = Vec::new();
    for n in 0..5 {
        let a = n as f32 / 5.;
        let b = (n + 1) as f32 / 5.;
        let range = (start + band * a, start + band * b);
        let color = |y, t: f32| blended(y, t.powf(1.8) * 0.96 * strength);
        let film = linear_gradient(
            180.,
            linear_color_stop(color(range.0, a), 0.),
            linear_color_stop(color(range.1, b), 1.),
        );
        patches.push((range, film));
    }
    for ((a, b), film) in patches {
        let bounds = Bounds::new(point(mask.left(), a), size(mask.size.width, b - a));
        for &(from, to) in &clear {
            let (from, to) = (from.max(a), to.min(b));
            if from >= to {
                continue;
            }
            let clip = Bounds::new(point(mask.left(), from), size(mask.size.width, to - from));
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                window.paint_quad(fill(bounds, film))
            });
        }
    }
}
