//! One stable presentation slot. Ring continuity is sampled here; lifecycle belongs to Model.
use crate::{
    model::{Model, PROGRESS_MS, ROTATION_MS, Stage},
    ring_glow,
    tokens::{self, Palette},
};
use gpui::{prelude::*, *};
use std::f32::consts::{FRAC_PI_2, TAU};

pub use crate::model::DirectoryFeedback;
use crate::model::{DirectoryPresentation, Progress};
impl DirectoryFeedback {
    pub fn label(self, language: crate::ui_text::Language) -> &'static str {
        match self {
            Self::Receiving => language.text("松开设为目录", "Drop to set folder"),
            Self::Saved => language.text("目录已更新", "Folder updated"),
        }
    }
    fn frame(self, p: Palette, at:u64, now:u64, reduced:bool) -> Frame {
        // Presentation only: neither feedback enters the download lifecycle or carries progress.
        let stage = if self == Self::Saved { Stage::Success } else { Stage::Cancelled };
        let motion = success_motion(now.saturating_sub(at), reduced);
        let color = if self == Self::Saved { p.neutral.blend(p.green.opacity(motion.color_mix)) } else { p.neutral };
        let mut progress = Progress::new(0., at); progress.update(1., at);
        Frame { stage, previous: stage, color, previous_color: p.neutral, palette: p,
            start: 0., sweep: if reduced { 1. } else { progress.sample(now) }, blue_trace: 0., symbol: 0.,
            mix: if self == Self::Saved { motion.label_mix } else { crate::model::label_mix_at(stage, at, now, reduced) },
            percent: 0., center_alpha: 0., icon: None, shade: 0., symbol_scale: if self == Self::Saved { motion.scale } else { 1. } }
    }
    fn ring_frame(self, p: Palette, at:u64, now:u64, reduced:bool) -> Option<Frame> {
        (self == Self::Saved).then(|| self.frame(p, at, now, reduced))
    }
}

pub fn directory_feedback(p: Palette, state: DirectoryPresentation, language: crate::ui_text::Language, now:u64, reduced:bool) -> Div {
    let feedback = state.feedback;
    let frame = feedback.frame(p, state.at, now, reduced);
    let alpha = state.alpha(now, reduced);
    let color = if feedback == DirectoryFeedback::Saved { frame.color }
        else { p.neutral.opacity(if p.night { 1. } else { 0.8 }) };
    let offset = if feedback == DirectoryFeedback::Saved && state.exiting() { 0. } else { (1. - alpha) * 5. };
    div().absolute().top(px(offset)).w(px(96.)).h(px(75.)).opacity(alpha)
        .when_some(feedback.ring_frame(p, state.at, now, reduced), |s, frame| s.child(ring(frame)))
        .child(div().absolute().left(px(23.)).top_0().size(px(50.))
            .flex().items_center().justify_center()
            .child(div().relative().size(px(ring_glow::FOLDER_SIZE * frame.symbol_scale))
                .child(ring_glow::folder(color.opacity(tokens::RING_GLOW_OPACITY), frame.symbol_scale))
                .child(svg().path("icons/folder.svg").size_full().text_color(color))))
        .child(label_with_color(frame, Some(feedback.label(language).into()),
            if feedback == DirectoryFeedback::Saved { p.green } else { p.neutral },
            if feedback == DirectoryFeedback::Saved { DirectoryFeedback::Receiving.label(language).into() } else { String::new() }, false))
}

struct SuccessMotion { color_mix:f32, label_mix:f32, scale:f32 }
fn success_motion(elapsed:u64, reduced:bool) -> SuccessMotion {
    if reduced { return SuccessMotion { color_mix:1., label_mix:1., scale:1. }; }
    let settle = elapsed.saturating_sub(PROGRESS_MS + 180) as f32 / 1000.;
    SuccessMotion {
        color_mix: (elapsed.saturating_sub(PROGRESS_MS) as f32 / 110.).clamp(0., 1.),
        label_mix: (elapsed.saturating_sub(PROGRESS_MS + 50) as f32 / 160.).clamp(0., 1.),
        scale: if elapsed >= PROGRESS_MS + 180 && settle < 0.25 {
            1. - 0.025 * (-18. * settle).exp() * (40. * settle).cos()
        } else { 1. },
    }
}

#[derive(Clone, Copy)]
pub struct Finishing {
    pub since: u64,
    pub icon: &'static str,
}
impl Finishing {
    pub fn show_detail(self, now: u64) -> bool {
        now.saturating_sub(self.since) >= 300
    }
}

#[derive(Clone, Copy)]
pub struct Frame {
    stage: Stage,
    previous: Stage,
    color: Hsla,
    previous_color: Hsla,
    palette: Palette,
    start: f32,
    sweep: f32,
    blue_trace: f32,
    symbol: f32,
    mix: f32,
    percent: f32,
    center_alpha: f32,
    icon: Option<&'static str>,
    shade: f32,
    symbol_scale: f32,
}
impl Frame {
    /// Whole-job percentage is unavailable; retain the accepted blue/glow with an honest moving arc.
    fn indeterminate(mut self, now: u64, reduced: bool) -> Self {
        if matches!(self.stage, Stage::Downloading | Stage::Transcoding) {
            self.start = if reduced { 0. } else { now as f32 / crate::model::ROTATION_MS as f32 };
            self.sweep = 0.72;
        }
        self.center_alpha = 0.;
        self
    }
}
#[derive(Default)]
pub struct Indicator {
    last: Option<Frame>,
    holding: bool,
    spin: Option<(f32, u64)>,
    unknown: bool,
    transition: Option<(Frame, u64, f32)>,
}
impl Indicator {
    pub fn sample(&mut self, m: &Model, p: Palette, now: u64, unknown: bool, finishing: Option<Finishing>) -> Frame {
        let percent_available = !unknown;
        let unknown = unknown && matches!(m.stage, Stage::Downloading | Stage::Transcoding);
        let (start, sweep) = m.arc(now);
        let elapsed = now.saturating_sub(m.stage_at);
        let success = success_motion(elapsed, m.reduced);
        let closure = m.stage == Stage::Success && !m.reduced && elapsed < PROGRESS_MS;
        let mut color = if closure {
            p.ring(m.previous)
        } else {
            p.ring(m.stage)
        };
        if !m.reduced && m.stage == Stage::Downloading && m.previous == Stage::Resolving {
            color = p
                .ring(m.previous)
                .blend(color.opacity((elapsed as f32 / 180.).clamp(0., 1.)));
        }
        if !m.reduced && m.stage == Stage::Success && !closure {
            color = p
                .ring(m.previous)
                .blend(color.opacity(success.color_mix));
        }
        if !m.reduced && matches!(m.stage, Stage::Failure | Stage::Partial) {
            color = p
                .ring(m.previous)
                .blend(color.opacity((elapsed.saturating_sub(70) as f32 / 110.).clamp(0., 1.)));
            if elapsed < 70 {
                color = p.ring(m.previous);
            }
        }
        let center_alpha = match m.stage {
            Stage::Downloading if m.previous == Stage::Resolving && !m.reduced => {
                (elapsed as f32 / 160.).clamp(0., 1.)
            }
            Stage::Downloading | Stage::Transcoding => 1.,
            Stage::Success if !m.reduced => {
                (1. - elapsed as f32 / PROGRESS_MS as f32).clamp(0., 1.)
            }
            Stage::Failure | Stage::Partial
                if !m.reduced && matches!(m.previous, Stage::Downloading | Stage::Transcoding) =>
            {
                (1. - elapsed.saturating_sub(70) as f32 / 120.).clamp(0., 1.)
            }
            _ => 0.,
        };
        let mix = if m.stage == Stage::Success && !m.reduced {
            success.label_mix
        } else {
            m.label_mix(now)
        };
        let symbol_scale = if m.stage == Stage::Success { success.scale } else { 1. };
        let frame = Frame {
            stage: m.stage,
            previous: m.previous,
            color,
            previous_color: p.ring(m.previous),
            palette: p,
            start,
            sweep,
            blue_trace: m.blue_trace(now),
            symbol: m.symbol(now),
            mix,
            percent: if m.reduced { m.progress.target } else { m.progress.sample(now) },
            center_alpha,
            icon: None,
            shade: 0.,
            symbol_scale,
        };
        let mut frame = if unknown { frame.indeterminate(now, m.reduced) } else { frame };
        if !percent_available { frame.center_alpha = 0.; }
        let finishing = finishing.filter(|_| m.stage == Stage::Downloading);
        if let Some(finish) = finishing {
            // Keep the visible length, even halfway through a progress correction.
            if let Some(last) = self.last.filter(|f| f.stage.active()) {
                (frame.start, frame.sweep) = (last.start, last.sweep);
            } else {
                frame.start = 0.;
            }
            frame.center_alpha = 0.;
            frame.icon = finish.show_detail(now).then_some(finish.icon);
            if !m.reduced {
                self.spin.get_or_insert((frame.start.rem_euclid(1.), now));
                frame.shade = 1.;
            }
        }
        // A short processing event can lead straight back to audio transfer.
        // Keep the same clock through that retarget and across all finishing icons.
        if !unknown || m.reduced { self.spin = None; }
        if m.reduced || m.stage == Stage::Idle {
            self.transition = None;
        } else if let Some(last) = self.last
            && last.stage != Stage::Idle
            && (last.stage != m.stage || self.unknown != unknown || self.holding != finishing.is_some())
        {
            self.transition = Some((last, now, (last.start - frame.start).round()));
        }
        if let Some((from, at, turns)) = self.transition {
            let duration = if m.stage == Stage::Success { PROGRESS_MS } else { crate::model::ENTER_MS };
            let t = (now.saturating_sub(at) as f32 / duration as f32).clamp(0., 1.);
            let eased = 1. - (1. - t).powi(3);
            // Sample the visible arc, including unknown progress, before any retarget.
            let target_sweep = if m.stage.terminal() { 1. } else { frame.sweep };
            frame.start = from.start + (frame.start + turns - from.start) * eased;
            frame.sweep = from.sweep + (target_sweep - from.sweep) * eased;
            frame.color = from.color.blend(frame.color.opacity(eased));
            frame.shade = from.shade + (frame.shade - from.shade) * eased;
            if from.shade > 0. && m.stage.terminal() { frame.start = from.start; }
            if t == 1. { self.transition = None; }
        }
        if let Some((start, at)) = self.spin {
            frame.start = (start + (now.saturating_sub(at) % ROTATION_MS) as f32 / ROTATION_MS as f32).fract();
        }
        self.last = Some(frame);
        self.holding = finishing.is_some();
        self.unknown = unknown;
        frame
    }
    pub fn animating(&self) -> bool {
        self.transition.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{Indicator, Model, Palette, Stage};
    fn display(indicator: &mut Indicator, model: &Model, now: u64, unknown: bool) -> super::Frame {
        indicator.sample(model, Palette::new(false), now, unknown, None)
    }
    #[test]
    fn finishing_holds_the_drawn_arc_and_never_delays_terminal_feedback() {
        for reduced in [false, true] {
            for unknown in [false, true] {
                for terminal in [Stage::Success, Stage::Failure, Stage::Cancelled] {
                    let mut model = Model::new(0, reduced);
                    let mut indicator = Indicator::default();
                    model.observed_state(Stage::Downloading, 0.91, 0);
                    model.progress.retarget(0.99, 960);
                    let before = display(&mut indicator, &model, 1000, unknown);
                    let finish = super::Finishing { since: 1001, icon: "icons/save.svg" };
                    let mut last = before;
                    for dt in [0, 149, 299, 300, 900, 1250, 1700] {
                        let f = indicator.sample(&model, Palette::new(false), 1001 + dt, true, Some(finish));
                        let turns = if reduced { 0. } else { dt as f32 / super::ROTATION_MS as f32 };
                        let offset = f.start - before.start - turns;
                        assert!((offset - offset.round()).abs() < 0.00001);
                        assert_eq!(f.sweep, before.sweep);
                        assert_eq!((f.symbol, f.center_alpha), (0., 0.));
                        assert_eq!(f.icon.is_some(), dt >= 300);
                        if dt >= 300 { assert_eq!(f.shade > 0., !reduced); }
                        last = f;
                    }
                    model.observed_state(terminal, 1., 2702);
                    let after = display(&mut indicator, &model, 2702, true);
                    assert_eq!((after.stage, after.icon, after.center_alpha), (terminal, None, 0.));
                    if !reduced { assert_eq!((after.start, after.sweep), (last.start, last.sweep)); }
                    assert_eq!(display(&mut indicator, &model, 3200, true).sweep, 1.);
                }
            }
        }
    }
    #[test]
    fn finishing_keeps_phase_through_audio_and_detail_changes() {
        let mut model = Model::new(0, false);
        model.observed_state(Stage::Downloading, 0.99, 0);
        let mut indicator = Indicator::default();
        display(&mut indicator, &model, 500, false);
        for dt in [0, 16, 38, 60, 120, 230, 280, 300, 417, 580, 1000, 1250, 1900] {
            let audio = (38..280).contains(&dt);
            let finish = (!audio).then_some(super::Finishing {
                since: if dt < 38 { 500 } else { 780 },
                icon: if dt < 1000 { "icons/clock.svg" } else { "icons/save.svg" },
            });
            let f = indicator.sample(&model, Palette::new(false), 500 + dt, true, finish);
            assert!((f.start - (dt % 1250) as f32 / 1250.).abs() < 0.00001);
            assert_eq!(f.icon.is_some(), dt >= 580);
            assert_eq!((f.symbol, f.center_alpha), (0., 0.));
            if dt <= 38 { assert_eq!(f.sweep, 0.99); }
            if dt >= 230 { assert_eq!(f.sweep, 0.72); }
        }
    }
    #[test]
    fn observed_encoding_keeps_the_visible_arc_at_the_phase_boundary() {
        let mut model = Model::new(0, false);
        let mut indicator = Indicator::default();
        model.observed_state(Stage::Downloading, 0.46, 0);
        let before = display(&mut indicator, &model, 1000, false);
        model.observed_state(Stage::Transcoding, 0., 1000);
        let after = display(&mut indicator, &model, 1000, true);
        assert_eq!(model.stage, Stage::Transcoding, "the real phase changes immediately");
        assert_eq!(after.color, before.color);
        assert_eq!(after.start, before.start);
        assert_eq!(after.sweep, before.sweep);
        assert_eq!(after.center_alpha, 0., "unknown encoding has no percentage");
    }
    #[test]
    fn terminal_closure_starts_from_the_unknown_arc_actually_drawn() {
        let mut model = Model::new(0, false);
        let mut indicator = Indicator::default();
        model.observed_state(Stage::Downloading, 0., 0);
        let before = display(&mut indicator, &model, 1000, true);
        model.observed_state(Stage::Success, 1., 1000);
        let after = display(&mut indicator, &model, 1000, false);
        assert_eq!(after.start, before.start);
        assert_eq!(after.sweep, before.sweep);
    }
    #[test]
    fn progress_mode_changes_and_interruptions_sample_the_current_frame_then_sleep() {
        for reduced in [false, true] {
            let mut model = Model::new(0, reduced);
            let mut indicator = Indicator::default();
            model.observed_state(Stage::Downloading, 0.46, 0);
            let before = display(&mut indicator, &model, 1000, false);
            let unknown = display(&mut indicator, &model, 1000, true);
            if reduced {
                assert_eq!((unknown.start, unknown.sweep), (0., 0.72));
                assert!(!indicator.animating());
            } else {
                assert_eq!((unknown.start, unknown.sweep), (before.start, before.sweep));
                let middle = display(&mut indicator, &model, 1090, true);
                assert!(middle.sweep > before.sweep && middle.sweep < 0.72);
                let corrected = display(&mut indicator, &model, 1090, false);
                assert_eq!((corrected.start, corrected.sweep), (middle.start, middle.sweep));
                model.observed_state(Stage::Transcoding, 0., 1090);
                let interrupted = display(&mut indicator, &model, 1090, true);
                assert_eq!(interrupted.color, corrected.color);
                let settled = display(&mut indicator, &model, 1270, true);
                assert_eq!(settled.color, Palette::new(false).orange);
                assert_eq!(settled.sweep, 0.72);
                assert!(!indicator.animating());
                model.set_reduced(true, 1270);
            }
            model.observed_state(Stage::Success, 1., 1270);
            let terminal = display(&mut indicator, &model, 1270, false);
            assert_eq!(terminal.sweep, 1.);
            assert_eq!(terminal.color, Palette::new(false).green);
            assert!(!indicator.animating());
        }
    }
    #[test]
    fn unknown_encoding_keeps_its_orange_arc_without_old_percentage() {
        for night in [false, true] {
            for reduced in [false, true] {
                let mut model = Model::new(0, reduced);
                model.observed_state(Stage::Transcoding, 0.9, 0);
                let p = Palette::new(night);
                let frame = Indicator::default().sample(&model, p, 1000, true, None);
                assert_eq!(frame.color, p.orange);
                assert_eq!(frame.sweep, 0.72);
                assert_eq!(frame.center_alpha, 0.);
                assert_eq!(frame.start == 0., reduced);
            }
        }
    }
    #[test]
    fn reduced_numeric_progress_matches_immediate_arc_without_tween() {
        let mut model = Model::new(0, true);
        model.state(Stage::Downloading, 0.2, 0);
        model.progress.retarget(0.8, 100);
        let frame = Indicator::default().sample(&model, Palette::new(false), 100, false, None);
        assert_eq!(frame.percent, 0.8);
        assert_eq!(frame.sweep, 0.8);
        model.set_reduced(false, 100);
        let frame = Indicator::default().sample(&model, Palette::new(false), 100, false, None);
        assert_eq!(frame.percent, model.progress.sample(100));
        assert_eq!(frame.percent, frame.sweep);
    }
    #[test]
    fn directory_feedback_keeps_folder_semantics_and_existing_status_palette() {
        use super::DirectoryFeedback;
        use crate::ui_text::Language;
        for night in [false, true] {
            let p = Palette::new(night);
            let receiving = DirectoryFeedback::Receiving.frame(p, 0, 0, true);
            let saved = DirectoryFeedback::Saved.frame(p, 0, 0, true);
            assert!(DirectoryFeedback::Receiving.ring_frame(p, 0, 0, true).is_none());
            assert!(DirectoryFeedback::Saved.ring_frame(p, 0, 0, true).is_some());
            assert_eq!(receiving.color, p.neutral);
            assert_eq!(saved.color, p.ring(Stage::Success));
            assert_eq!(saved.palette.pill(saved.stage), p.pill(Stage::Success));
            assert!(!receiving.stage.active());
            for frame in [receiving, saved] {
                assert_eq!(frame.center_alpha, 0., "folder feedback must not display a percentage");
                assert_eq!(frame.symbol, 0., "the folder is not replaced by a download check");
                assert_eq!(frame.blue_trace, 0.);
            }
        }
        assert_eq!(DirectoryFeedback::Receiving.label(Language::English), "Drop to set folder");
        assert_eq!(DirectoryFeedback::Saved.label(Language::Chinese), "目录已更新");
        assert_ne!(DirectoryFeedback::Saved.label(Language::Chinese), Stage::Success.name());
    }
    #[test]
    fn directory_motion_samples_the_same_success_ring_label_and_settle_clock() {
        use super::DirectoryFeedback;
        let p = Palette::new(false);
        let mut model = Model::new(0, false);
        model.state(Stage::Cancelled, 0., 0);
        model.state(Stage::Success, 1., 10);
        let mut indicator = Indicator::default();
        for elapsed in [0, 80, 219, 220, 270, 330, 400, 500, 700] {
            let folder = DirectoryFeedback::Saved.frame(p, 10, 10 + elapsed, false);
            let download = indicator.sample(&model, p, 10 + elapsed, false, None);
            assert_eq!(folder.sweep, download.sweep);
            assert_eq!(folder.mix, download.mix);
            assert_eq!(folder.symbol_scale, download.symbol_scale);
            assert_eq!(folder.symbol, 0.);
            assert_eq!(folder.center_alpha, 0.);
        }
        assert_eq!(DirectoryFeedback::Saved.frame(p, 10, 10, false).sweep, 0.);
        assert_eq!(DirectoryFeedback::Saved.frame(p, 10, 340, false).color, p.green);
    }
}

fn dot(window: &mut Window, center: Point<Pixels>, radius: f32, color: Hsla) {
    window.paint_quad(quad(
        Bounds::new(
            point(center.x - px(radius), center.y - px(radius)),
            size(px(radius * 2.), px(radius * 2.)),
        ),
        px(radius),
        color,
        px(0.),
        transparent_black(),
        BorderStyle::Solid,
    ));
}
fn stroke(window: &mut Window, points: &[Point<Pixels>], width: f32, color: Hsla, closed: bool) {
    if points.len() < 2 || color.a <= 0. {
        return;
    }
    let mut path = PathBuilder::stroke(px(width));
    // Full circles have no end caps: translucent caps would stack into a fixed dot.
    path.add_polygon(if closed { &points[..points.len() - 1] } else { points }, closed);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
    if !closed {
        dot(window, points[0], width / 2., color);
        dot(window, *points.last().unwrap(), width / 2., color);
    }
}
/// The component preparation ring has its own geometry and never enters media ring/glow state.
pub fn preparation_ring(
    palette: Palette,
    fraction: Option<f32>,
    failed: bool,
    ready: bool,
    now: u64,
    reduced: bool,
) -> impl IntoElement {
    let color = if failed {
        palette.red
    } else if ready {
        palette.green
    } else {
        palette.orange
    };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let start = if fraction.is_some() || failed || ready || reduced {
                0.
            } else {
                now as f32 / 1250.
            };
            let sweep = if failed || ready {
                1.
            } else {
                fraction.unwrap_or(0.28)
            };
            let points = |start: f32, sweep: f32| {
                (0..=64)
                    .map(|i| {
                        let angle = (start + sweep * i as f32 / 64.) * TAU - FRAC_PI_2;
                        point(
                            center.x + px(7. * angle.cos()),
                            center.y + px(7. * angle.sin()),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            stroke(window, &points(0., 1.), 1.6, palette.border, true);
            if sweep > 0. {
                stroke(window, &points(start, sweep), 1.6, color, sweep >= 1.);
            }
        },
    )
    .size(px(24.))
}
fn arc(window: &mut Window, origin: Point<Pixels>, start: f32, sweep: f32, color: Hsla) {
    shaded_arc(window, origin, start, sweep, color, 0.);
}
fn shaded_arc(window: &mut Window, origin: Point<Pixels>, start: f32, sweep: f32, color: Hsla, shade: f32) {
    if sweep <= 0.0001 {
        return;
    }
    let sweep = sweep.clamp(0., 1.);
    let count = (sweep * 128.).ceil().max(2.) as usize;
    let points = (0..=count)
        .map(|i| {
            let angle = (start + sweep * i as f32 / count as f32) * TAU - FRAC_PI_2;
            point(
                origin.x + px(25. + 22.5 * angle.cos()),
                origin.y + px(25. + 22.5 * angle.sin()),
            )
        })
        .collect::<Vec<_>>();
    if shade <= 0. {
        stroke(window, &points, 5., color, sweep == 1.);
        return;
    }
    // Round caps can cover the last few percent. Turn a soft, lower-opacity
    // section with the stroke so its direction remains visible at native size.
    let mut path = PathBuilder::stroke(px(5.));
    if let PathStyle::Stroke(options) = &mut path.style { options.line_cap = LineCap::Round; }
    path.add_polygon(&points, false);
    if let Ok(path) = path.build() {
        window.paint_path(path, linear_gradient(start.rem_euclid(1.) * 360.,
            linear_color_stop(color, 0.55), linear_color_stop(color.opacity(1. - 0.82 * shade), 0.94)));
    }
}
fn draw_symbol(
    window: &mut Window,
    origin: Point<Pixels>,
    stage: Stage,
    fraction: f32,
    color: Hsla,
    scale: f32,
) {
    let points: Vec<[f32; 2]> = match stage {
        Stage::Success => vec![[17., 25.], [22.5, 30.5], [33., 20.]],
        Stage::Failure | Stage::Partial => vec![[19., 19.], [31., 31.]],
        Stage::Cancelled => vec![[18., 25.], [32., 25.]],
        _ => return,
    };
    let draw = |window: &mut Window, points: &[[f32; 2]], fraction: f32| {
        let points = points
            .iter()
            .map(|p| [25. + (p[0] - 25.) * scale, 25. + (p[1] - 25.) * scale])
            .collect::<Vec<_>>();
        let total: f32 = points
            .windows(2)
            .map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]))
            .sum();
        let mut left = total * fraction.clamp(0., 1.);
        let mut out = vec![point(
            origin.x + px(points[0][0]),
            origin.y + px(points[0][1]),
        )];
        for line in points.windows(2) {
            let length = (line[1][0] - line[0][0]).hypot(line[1][1] - line[0][1]);
            let t = (left / length).min(1.);
            out.push(point(
                origin.x + px(line[0][0] + (line[1][0] - line[0][0]) * t),
                origin.y + px(line[0][1] + (line[1][1] - line[0][1]) * t),
            ));
            left -= length;
            if left <= 0. {
                break;
            }
        }
        if fraction > 0. {
            stroke(window, &out, 2.8, color, false);
        }
    };
    if matches!(stage, Stage::Failure | Stage::Partial) {
        draw(window, &points, (fraction * 2.).min(1.));
        draw(
            window,
            &[[31., 19.], [19., 31.]],
            (fraction * 2. - 1.).max(0.),
        );
    } else {
        draw(window, &points, fraction);
    }
}

/// Static cleanup attention uses the Full indicator's geometry without changing job state.
pub fn cleanup_attention(p: Palette, label: &'static str) -> Div {
    div().relative().w(px(96.)).h(px(75.))
        .child(div().absolute().left(px(23.)).top_0().size(px(50.))
            .child(ring_glow::arc(0., 1., 10, p.orange.opacity(tokens::RING_GLOW_OPACITY)))
            .child(canvas(|_, _, _| (), move |bounds, _, window, _| {
                arc(window, bounds.origin, 0., 1., p.orange);
                stroke(window, &[
                    bounds.origin + point(px(25.), px(17.)),
                    bounds.origin + point(px(25.), px(27.)),
                ], 2.8, p.orange, false);
                dot(window, bounds.origin + point(px(25.), px(33.)), 1.4, p.orange);
            }).size(px(50.))))
        .child(div().absolute().left_0().top(px(59.)).w(px(96.)).h(px(16.))
            .rounded(px(8.)).bg(p.orange.opacity(0.08)).border_1().border_color(p.orange.opacity(0.3))
            .flex().items_center().justify_center().text_size(px(8.))
            .font_weight(FontWeight::MEDIUM).text_color(p.orange).child(label))
}

pub fn ring(f: Frame) -> impl IntoElement {
    let blur = tokens::ring_glow_blur(f.stage);
    let glow = tokens::RING_GLOW_OPACITY;
    div()
        .absolute()
        .left(px(23.))
        .top(px(0.))
        .size(px(50.))
        .when(f.stage != Stage::Idle, |s| {
            s.child(ring_glow::arc(
                0.,
                1.,
                blur,
                f.palette.blue.opacity(f.blue_trace * glow),
            ))
            .child(ring_glow::arc(
                f.start,
                f.sweep,
                blur,
                f.color.opacity(glow),
            ))
        })
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, window, _| {
                    if f.stage == Stage::Idle {
                        return;
                    }
                    arc(
                        window,
                        b.origin,
                        0.,
                        1.,
                        f.color.opacity(if f.stage == Stage::Resolving {
                            0.12
                        } else {
                            0.14
                        }),
                    );
                    if f.blue_trace > 0. {
                        arc(
                            window,
                            b.origin,
                            0.,
                            1.,
                            f.palette.blue.opacity(f.blue_trace),
                        );
                    }
                    if matches!(f.stage, Stage::Downloading | Stage::Transcoding) {
                        arc(window, b.origin, f.start, 1., f.color.opacity(0.3));
                    }
                    shaded_arc(window, b.origin, f.start, f.sweep, f.color, f.shade);
                    draw_symbol(window, b.origin, f.stage, f.symbol, f.color, f.symbol_scale);
                },
            )
            .absolute()
            .size(px(50.)),
        )
}
pub fn center(f: Frame) -> impl IntoElement {
    div()
        .absolute()
        .left(px(23.))
        .top(px(0.))
        .size(px(50.))
        .flex()
        .items_center()
        .justify_center()
        .font_family(tokens::LATIN_FONT)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(f.color)
        .when_some(f.icon, |s, icon| s.child(svg().path(icon).size(px(18.)).text_color(f.color)))
        .when(f.center_alpha > 0., |s| s.opacity(f.center_alpha)
            .child(format!("{}%", (f.percent * 100.).round() as u32)))
}
pub fn label(f: Frame) -> impl IntoElement {
    label_with_text(f, None)
}
pub fn label_with_text(f: Frame, text: Option<String>) -> impl IntoElement {
    let live = text.is_some();
    label_with_color(f, text, f.palette.ring(f.stage), f.previous.name().into(), live)
}
fn label_with_color(f: Frame, text: Option<String>, color: Hsla, previous:String, live:bool) -> Div {
    let p = f.palette;
    div()
        .absolute()
        .left(px(0.))
        .top(px(59.))
        .w(px(96.))
        .h(px(16.))
        .rounded(px(8.))
        .bg(p.pill(f.stage))
        .border_1()
        .border_color(color.opacity(0.3))
        .opacity(if f.stage == Stage::Idle { 0. } else { 1. })
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(-2. * f.mix))
                .h(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(8.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(f.previous_color)
                .opacity(if live { 0. } else { 1. - f.mix })
                .child(previous),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(if live { 0. } else { 2. * (1. - f.mix) }))
                .h(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(8.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .opacity(if live { 1. } else { f.mix })
                .child(text.unwrap_or_else(|| f.stage.name().into())),
        )
}
