use crate::capture_annotation::{Annotation, Point, Tool, swap_red_blue};
use ameow_next::screen_recording::RecordingSession;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// Media-clock history. An ended mark remains available for earlier output frames.
#[derive(Default)]
pub(super) struct Timeline {
    marks: Vec<Mark>,
}

struct Mark {
    annotation: Annotation,
    samples: Vec<(Duration, Point)>,
    end: Option<Duration>,
    basis: (u32, u32),
}

impl Timeline {
    pub(super) fn begin(
        &mut self,
        mut annotation: Annotation,
        at: Duration,
        basis: (u32, u32),
    ) -> usize {
        let first = annotation.points[0];
        annotation.points.clear();
        let id = self.marks.len();
        self.marks.push(Mark {
            annotation,
            samples: vec![(at, first)],
            end: None,
            basis: (basis.0.max(1), basis.1.max(1)),
        });
        id
    }

    pub(super) fn point(&mut self, id: usize, at: Duration, mut point: Point, basis: (u32, u32)) {
        let Some(mark) = self.marks.get_mut(id) else {
            return;
        };
        if mark.end.is_some() || !point.x.is_finite() || !point.y.is_finite() {
            return;
        }
        point.x *= mark.basis.0 as f32 / basis.0.max(1) as f32;
        point.y *= mark.basis.1 as f32 / basis.1.max(1) as f32;
        let at = at.max(
            mark.samples
                .last()
                .map_or(Duration::ZERO, |sample| sample.0),
        );
        mark.samples.push((at, point));
    }

    pub(super) fn finish(&mut self, id: usize) {
        if id + 1 == self.marks.len() {
            let mark = &self.marks[id];
            if !matches!(mark.annotation.tool, Tool::Text | Tool::Number) && mark.samples.len() < 2
            {
                self.marks.pop();
            }
        }
    }

    pub(super) fn undo(&mut self, at: Duration) {
        if let Some(mark) = self.marks.iter_mut().rev().find(|mark| mark.end.is_none()) {
            mark.end = Some(at.max(mark.samples[0].0));
        }
    }

    pub(super) fn clear(&mut self, at: Duration) {
        for mark in self.marks.iter_mut().filter(|mark| mark.end.is_none()) {
            mark.end = Some(at.max(mark.samples[0].0));
        }
    }

    pub(super) fn visible(&self, at: Duration, width: u32, height: u32) -> Vec<Annotation> {
        self.marks
            .iter()
            .filter_map(|mark| {
                if mark.samples[0].0 > at || mark.end.is_some_and(|end| at >= end) {
                    return None;
                }
                let samples = mark.samples.partition_point(|sample| sample.0 <= at);
                let mut annotation = mark.annotation.clone();
                annotation.points = match annotation.tool {
                    Tool::Pen | Tool::Highlight => mark.samples[..samples]
                        .iter()
                        .map(|sample| sample.1)
                        .collect(),
                    Tool::Text | Tool::Number => vec![mark.samples[0].1],
                    _ if samples >= 2 => vec![mark.samples[0].1, mark.samples[samples - 1].1],
                    _ => return None,
                };
                if matches!(annotation.tool, Tool::Pen | Tool::Highlight)
                    && annotation.points.len() < 2
                {
                    return None;
                }
                let sx = width as f32 / mark.basis.0 as f32;
                let sy = height as f32 / mark.basis.1 as f32;
                for point in &mut annotation.points {
                    point.x *= sx;
                    point.y *= sy;
                }
                let scale = sx.min(sy);
                annotation.style.width = (annotation.style.width * scale).clamp(0.5, 256.);
                annotation.style.font_size = (annotation.style.font_size * scale).clamp(4., 512.);
                annotation.style.mosaic_size =
                    ((annotation.style.mosaic_size as f32 * scale).round() as u32).clamp(2, 256);
                annotation.style.brush_size =
                    ((annotation.style.brush_size as f32 * scale).round() as u32).clamp(1, 512);
                Some(annotation)
            })
            .collect()
    }
}

/// Composite only the affected patches, preserving the source frame and BGRA ordering.
#[cfg(test)]
pub(super) fn paint(
    at: Duration,
    width: u32,
    height: u32,
    bgra: &mut [u8],
    marks: &Timeline,
) -> Result<(), String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Recording frame dimensions overflow")?;
    if width == 0 || height == 0 || bgra.len() != expected {
        return Err("Invalid recording frame".into());
    }
    paint_visible(width, height, bgra, marks.visible(at, width, height))
}

fn paint_visible(
    width: u32,
    height: u32,
    bgra: &mut [u8],
    visible: Vec<Annotation>,
) -> Result<(), String> {
    for annotation in visible {
        if let Some((origin, mut patch)) =
            annotation.preview_patch(bgra, width, height, Point::default())?
        {
            swap_red_blue(&mut patch.rgba);
            let x = origin.x as usize;
            let y = origin.y as usize;
            let row_bytes = patch.width as usize * 4;
            for row in 0..patch.height as usize {
                let source = row * row_bytes;
                let target = ((y + row) * width as usize + x) * 4;
                bgra[target..target + row_bytes]
                    .copy_from_slice(&patch.rgba[source..source + row_bytes]);
            }
        }
    }
    Ok(())
}

pub(super) fn install_painter(session: &RecordingSession, timeline: Arc<Mutex<Timeline>>) {
    session.set_lazy_frame_painter(Box::new(move |at, width, height, bgra| {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(bgra.len()) {
            return Err("Invalid recording frame".into());
        }
        let marks = timeline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .visible(at, width, height);
        if marks.is_empty() {
            return Ok(());
        }
        paint_visible(width, height, bgra, marks)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture_annotation::Style;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }
    fn pixels(timeline: &Timeline, at: u64) -> Vec<u8> {
        let mut frame = vec![255; 32 * 32 * 4];
        paint(ms(at), 32, 32, &mut frame, timeline).unwrap();
        frame
    }
    #[test]
    fn stroke_grows_in_media_time_and_undo_preserves_previous_frames() {
        let mut timeline = Timeline::default();
        let id = timeline.begin(
            Annotation::new(Tool::Pen, Point::new(3., 3.), Style::default()),
            ms(100),
            (32, 32),
        );
        timeline.point(id, ms(200), Point::new(12., 3.), (32, 32));
        timeline.point(id, ms(300), Point::new(25., 3.), (32, 32));
        let blank = pixels(&timeline, 99);
        let partial = pixels(&timeline, 250);
        let complete = pixels(&timeline, 350);
        assert_ne!(partial, blank);
        assert_ne!(complete, partial);
        timeline.undo(ms(400));
        assert_eq!(pixels(&timeline, 350), complete);
        assert_eq!(pixels(&timeline, 400), blank);
    }
    #[test]
    fn clear_affects_only_current_and_future_frames() {
        let mut timeline = Timeline::default();
        let mark = Annotation::new(Tool::Number, Point::new(16., 16.), Style::default());
        timeline.begin(mark, ms(100), (32, 32));
        let visible = pixels(&timeline, 150);
        let blank = pixels(&timeline, 50);
        assert_ne!(visible, blank);
        timeline.clear(ms(200));
        assert_eq!(pixels(&timeline, 150), visible);
        assert_eq!(pixels(&timeline, 200), blank);
    }
    #[test]
    fn invalid_frame_buffer_returns_an_error() {
        assert!(paint(Duration::ZERO, 10, 10, &mut [0; 4], &Timeline::default()).is_err());
    }
    #[test]
    fn mark_follows_resized_source_frame() {
        let mut timeline = Timeline::default();
        let id = timeline.begin(
            Annotation::new(Tool::Pen, Point::new(8., 8.), Style::default()),
            ms(1),
            (32, 32),
        );
        timeline.point(id, ms(2), Point::new(48., 16.), (64, 64));
        let mut frame = vec![255; 64 * 64 * 4];
        paint(ms(3), 64, 64, &mut frame, &timeline).unwrap();
        let on_line = (16 * 64 + 32) * 4;
        let off_line = (8 * 64 + 32) * 4;
        assert_ne!(&frame[on_line..on_line + 4], &[255, 255, 255, 255]);
        assert_eq!(&frame[off_line..off_line + 4], &[255, 255, 255, 255]);
    }

    #[test]
    fn all_six_groups_paint_then_disappear_without_erasing_history() {
        let basis = (128, 80);
        let base: Vec<u8> = (0..basis.0 * basis.1)
            .flat_map(|i| [(i % 251) as u8, 92, 23, 255])
            .collect();
        for tool in [
            Tool::Arrow,
            Tool::RegionOutline,
            Tool::Pen,
            Tool::Mosaic,
            Tool::Text,
            Tool::Number,
        ] {
            let mut timeline = Timeline::default();
            let mut a = Annotation::new(tool, Point::new(25., 24.), Style::default());
            if tool == Tool::Text {
                a.text = "录屏".into();
            }
            let id = timeline.begin(a, ms(20), basis);
            if !matches!(tool, Tool::Number | Tool::Text) {
                timeline.point(id, ms(40), Point::new(96., 57.), basis);
            }
            timeline.finish(id);
            timeline.undo(ms(75));
            let mut drawn = base.clone();
            paint(ms(60), basis.0, basis.1, &mut drawn, &timeline).unwrap();
            assert!(drawn != base, "{tool:?} should paint");
            let mut after = base.clone();
            paint(ms(76), basis.0, basis.1, &mut after, &timeline).unwrap();
            assert!(after == base, "{tool:?} must disappear after undo");
        }
    }
}
