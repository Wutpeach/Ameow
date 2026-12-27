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
    edge: Edge,
    line: Line,
    origin: Point<Pixels>,
    shaped: ShapedLine,
    selection: Option<(Pixels, Pixels)>,
    sigma: f32,
}

#[derive(Clone, Copy)]
enum Edge { Top, Bottom }

fn clear_center(
    mask: Bounds<Pixels>,
    rows: impl IntoIterator<Item = (Edge, Pixels, Pixels)>,
) -> Bounds<Pixels> {
    let mut top = mask.top();
    let mut bottom = mask.bottom();
    for (edge, y, height) in rows {
        match edge {
            Edge::Top => top = top.max(y + height),
            Edge::Bottom => bottom = bottom.min(y),
        }
    }
    top = top.clamp(mask.top(), mask.bottom());
    bottom = bottom.clamp(top, mask.bottom());
    Bounds::from_corners(point(mask.left(), top), point(mask.right(), bottom))
}

impl TextLeaf {
    fn rows(&self, window: &Window, cx: &App) -> Vec<Row> {
        let view = self.owner.read(cx);
        let Some(layout) = view.current_layout(window) else {
            return Vec::new();
        };
        let mask = window.content_mask().bounds;
        let strength = if view.reduced { 0. } else { (-layout.scroll.y / px(16.)).clamp(0., 1.) };
        let Some(geometry) = layout.geometry.get(&self.id) else {
            return Vec::new();
        };
        let bounds = geometry.bounds();
        let height = geometry.line_height();
        let band = (height * 1.6).min(mask.size.height * 0.29);
        let limit = mask.top() + band;
        let bottom_start = chrome::editor_clear_bottom(window.viewport_size());
        let bottom_band = (mask.bottom() - bottom_start).max(px(1.));
        if band <= px(0.) || bounds.bottom() <= mask.top() || bounds.top() >= mask.bottom() {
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
        while start < text.len() && top < mask.bottom() {
            let end = end_of_row(top);
            if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                return Vec::new();
            }
            let distance = ((top + height / 2. - mask.top()) / band).clamp(0., 1.);
            let progress = if top + height / 2. >= limit { 0. } else {
                if caret.is_some_and(|y| y >= top && y < top + height) && top >= mask.top() {
                    0.
                } else {
                    (1. - distance).powi(2) * strength
                }
            };
            let bottom = ((top + height / 2. - bottom_start) / bottom_band).clamp(0., 1.);
            let top_edge = strength > 0. && top + height / 2. < limit;
            if !top_edge && bottom == 0. {
                top += height;
                start = end;
                continue;
            }
            let scale = 1. - 0.075 * progress;
            let alpha = (1. - 0.93 * progress * progress) * (1. - 0.7 * bottom * bottom);
            let sigma = (2.15 * progress).max(2.8 * bottom);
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
                edge: if top_edge { Edge::Top } else { Edge::Bottom },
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
        if rows.iter().all(|row| row.line.alpha == 1.) {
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
        if rows.is_empty() {
            child.paint(window, cx);
            return;
        }
        // Keep GPUI's paragraph, selection and hit geometry between the softened edge rows.
        let mask = window.content_mask().bounds;
        let center = clear_center(mask, rows.iter().map(|row| (row.edge, row.line.top, row.line.height)));
        window.with_content_mask(Some(ContentMask { bounds: center }), |window| child.paint(window, cx));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if rows.iter().any(|row| matches!(row.edge, Edge::Top))
            && rows.iter().any(|row| matches!(row.edge, Edge::Bottom))
        {
            let view = self.owner.read(cx);
            let mut bounds = view.chrome_bounds.borrow_mut();
            bounds.insert("text-both-edges", mask);
            bounds.insert("text-clear-center", center);
        }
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

pub(super) fn paint_bottom(view: &NotesWindow, window: &mut Window) {
    let mask = window.content_mask().bounds;
    let start = chrome::editor_clear_bottom(window.viewport_size()).max(mask.top());
    let band = mask.bottom() - start;
    if band <= px(0.) { return; }
    let (top, bottom) = chrome::notes_film_colors(view.night);
    let (top, bottom) = (Rgba::from(top), Rgba::from(bottom));
    let viewport_height = window.viewport_size().height;
    let blended = |y: Pixels, alpha: f32| {
        let t = (y / viewport_height).clamp(0., 1.);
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
    // Each strip clips the same full-height quad so the entire 18px arc survives.
    let bounds = Bounds::new(point(mask.left(), start), size(mask.size.width, band));
    for n in 0..8 {
        let a = n as f32 / 8.;
        let b = (n + 1) as f32 / 8.;
        let range = (start + band * a, start + band * b);
        let color = |y, t: f32| blended(y, (t * 1.5).min(1.).powi(2) * 0.96);
        let film = linear_gradient(180.,
            linear_color_stop(color(range.0, a), a),
            linear_color_stop(color(range.1, b), b));
        let strip = Bounds::new(point(mask.left(), range.0),
            size(mask.size.width, range.1 - range.0));
        window.with_content_mask(Some(ContentMask { bounds: strip }), |window| {
            window.paint_quad(fill(bounds, film).corner_radii(Corners {
                top_left: px(0.),
                top_right: px(0.),
                bottom_right: px(chrome::NOTES_SURFACE_RADIUS),
                bottom_left: px(chrome::NOTES_SURFACE_RADIUS),
            }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn two_soft_edges_keep_a_single_clear_center() {
        let mask = Bounds::new(point(px(20.), px(40.)), size(px(328.), px(400.)));
        let center = clear_center(mask, [
            (Edge::Top, px(35.), px(22.)),
            (Edge::Top, px(57.), px(22.)),
            (Edge::Bottom, px(365.), px(22.)),
            (Edge::Bottom, px(387.), px(22.)),
            (Edge::Bottom, px(409.), px(22.)),
        ]);
        assert_eq!(center, Bounds::new(point(px(20.), px(79.)), size(px(328.), px(286.))));
    }

    #[test]
    fn bottom_only_softening_keeps_the_ordinary_top() {
        let mask = Bounds::new(point(px(20.), px(40.)), size(px(328.), px(400.)));
        assert_eq!(clear_center(mask, [(Edge::Bottom, px(365.), px(22.))]),
            Bounds::new(point(px(20.), px(40.)), size(px(328.), px(325.))));
    }

    #[test]
    fn touching_edge_bands_leave_an_empty_center() {
        let mask = Bounds::new(point(px(20.), px(40.)), size(px(280.), px(80.)));
        let center = clear_center(mask, [(Edge::Top, px(40.), px(50.)),
            (Edge::Bottom, px(85.), px(22.))]);
        assert_eq!(center, Bounds::new(point(px(20.), px(90.)), size(px(280.), px(0.))));
    }
}
