//! Finite presentation for the existing Full actions. No command or window authority.
use crate::ui_motion::Scalar;
use unicode_segmentation::UnicodeSegmentation;

pub const BUTTON: f32 = 28.;
pub const HOVER_BUTTON: f32 = 36.;
pub const PITCH: f32 = 34.;
pub const DRAW_WIDTH: f32 = 46.;
pub const DRAW_INSET: f32 = (DRAW_WIDTH - PITCH) * 0.5;
pub const ROW_TOP: f32 = 4.;
pub const ROW_CENTER: f32 = 16.;
pub const END_PADDING: f32 = 2.;
pub const VIEWPORT: f32 = 184.;
pub const RIGHT_EXTENSION: f32 = 122.;
pub const GAP: f32 = 12.;
const QUIET_MS: u64 = 170;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolAction {
    Paste,
    Folder,
    Queue,
    Screenshot,
    Recording,
    Notes,
    Settings,
}
impl ToolAction {
    pub const ALL: [Self; 7] = [Self::Paste, Self::Folder, Self::Queue, Self::Screenshot, Self::Recording, Self::Notes, Self::Settings];
    pub fn name(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Paste, false) => "粘贴下载",
            (Self::Paste, true) => "Paste URL",
            (Self::Folder, false) => "打开目录",
            (Self::Folder, true) => "Open folder",
            (Self::Queue, false) => "下载队列",
            (Self::Queue, true) => "Downloads",
            (Self::Settings, false) => "设置",
            (Self::Settings, true) => "Settings",
            (Self::Notes, false) => "浮动笔记",
            (Self::Notes, true) => "Notes",
            (Self::Screenshot, false) => "截图",
            (Self::Screenshot, true) => "Screenshot",
            (Self::Recording, false) => "录屏",
            (Self::Recording, true) => "Recording",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Paste => "icons/clipboard-paste.svg",
            Self::Folder => "icons/folder.svg",
            Self::Queue => "icons/list.svg",
            Self::Settings => "icons/settings.svg",
            Self::Notes => "icons/pencil.svg",
            Self::Screenshot => "icons/camera.svg",
            Self::Recording => "icons/video.svg",
        }
    }
}

pub fn name_parts(name: &str) -> Vec<String> {
    let parts: Vec<_> = name.graphemes(true).map(str::to_owned).collect();
    if !parts.is_empty()
        && parts.len() <= 4
        && name
            .chars()
            .any(|c| matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x2fa1f))
    {
        parts
    } else {
        vec![name.to_owned()]
    }
}

#[derive(Clone, Copy)]
struct Press {
    start: f32,
    base_y: f32,
    base_index: usize,
    dragging: bool,
}
pub struct ToolbarPresentation {
    open: bool,
    entries: Vec<Scalar>,
    hover_scale: Vec<Scalar>,
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
    pub selected: usize,
    pub label: Option<usize>,
    pub label_width: f32,
    label_parts: [Scalar; 4],
    leave_at: Option<u64>,
    pub index: usize,
    pub y: f32,
    pub viewport: f32,
    target: f32,
    velocity: f32,
    last_tick: u64,
    press: Option<Press>,
    wheel_sum: f32,
    wheel_last: Option<u64>,
    wheel_locked: bool,
    blocked_until: u64,
    reduced: bool,
    whole_word: bool,
}
impl Default for ToolbarPresentation {
    fn default() -> Self {
        Self::new(ToolAction::ALL.len())
    }
}
impl ToolbarPresentation {
    pub fn new(count: usize) -> Self {
        Self {
            open: false,
            entries: vec![Scalar::default(); count],
            hover_scale: vec![Scalar::default(); count],
            hovered: None,
            pressed: None,
            selected: 0,
            label: None,
            label_width: 78.,
            label_parts: [Scalar::default(); 4],
            leave_at: None,
            index: 0,
            y: 0.,
            viewport: VIEWPORT,
            target: 0.,
            velocity: 0.,
            last_tick: 0,
            press: None,
            wheel_sum: 0.,
            wheel_last: None,
            wheel_locked: false,
            blocked_until: 0,
            reduced: false,
            whole_word: false,
        }
    }
    pub fn whole_word(&mut self, value: bool) {
        self.whole_word = value;
    }
    pub fn show(&mut self, open: bool, now: u64, reduced: bool) {
        if self.open == open {
            return;
        }
        let fresh = !self.visible(now);
        self.open = open;
        for (i, value) in self.entries.iter_mut().enumerate() {
            let delay = if open && fresh && !reduced {
                (i as u64 * 28).min(84)
            } else {
                0
            };
            value.set(
                if open { 1. } else { 0. },
                now + delay,
                if reduced {
                    70
                } else if open {
                    240
                } else {
                    100
                },
                false,
            );
        }
        if !open {
            self.cancel(now, reduced);
            self.hover(None, now, reduced);
        }
    }
    pub fn visible(&self, now: u64) -> bool {
        self.open || self.entries.iter().any(|v| v.sample(now) > 0.001)
    }
    pub fn entry(&self, i: usize, now: u64) -> f32 {
        self.entries[i].sample(now)
    }
    pub fn scale(&self, i: usize, now: u64) -> f32 {
        1. + (HOVER_BUTTON / BUTTON - 1.) * self.hover_scale[i].sample(now)
    }
    pub fn label_alpha(&self, part: usize, now: u64) -> f32 {
        self.label_parts[part.min(3)].sample(now)
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn is_dragging(&self) -> bool {
        self.press.is_some_and(|p| p.dragging)
    }
    pub fn overflow(&self) -> bool {
        self.max_offset() > 0.
    }
    pub fn row_y(&self, index: usize) -> f32 {
        ROW_TOP + index as f32 * PITCH + self.y
    }
    pub fn max_offset(&self) -> f32 {
        let content = if self.entries.is_empty() { 0. } else {
            ROW_TOP + (self.entries.len() - 1) as f32 * PITCH + ROW_CENTER + HOVER_BUTTON * 0.5 + END_PADDING
        };
        (content - self.viewport).max(0.)
    }
    pub fn set_viewport(&mut self, viewport: f32, reduced: bool) {
        if self.viewport == viewport { return; }
        self.viewport = viewport;
        self.snap(self.index, reduced);
    }
    fn max_index(&self) -> usize {
        (self.max_offset() / PITCH).ceil() as usize
    }
    fn offset_at(&self, index: usize) -> f32 {
        (index as f32 * PITCH).min(self.max_offset())
    }
    pub fn hidden_above(&self) -> bool { self.y < -0.001 }
    pub fn hidden_below(&self) -> bool { self.y > -self.max_offset() + 0.001 }
    pub fn hit_span(&self, index: usize) -> Option<[f32; 2]> {
        let row = self.row_y(index);
        let top = row.max(if self.hidden_above() { 1. } else { 0. });
        let bottom = (row + PITCH).min(if self.hidden_below() { self.viewport - 8. } else { self.viewport });
        (bottom > top && self.mask_alpha(row + ROW_CENTER) > 0.05).then_some([top, bottom])
    }
    pub fn busy(&self) -> bool {
        self.press.is_some_and(|p| p.dragging)
            || self.wheel_last.is_some() && !self.wheel_locked
            || self.velocity.abs() >= 5.
            || (self.y - self.target).abs() >= 0.35
    }
    pub fn can_click(&self, now: u64) -> bool {
        self.open && !self.busy() && now >= self.blocked_until
    }
    pub fn hover(&mut self, index: Option<usize>, now: u64, reduced: bool) {
        self.leave_at = None;
        let index = index.filter(|i| {
            self.open
                && !self.busy()
                && *i < self.entries.len()
                && self.hit_span(*i).is_some()
        });
        if self.hovered == index {
            return;
        }
        let same_label = self.label == index;
        self.hovered = index;
        for (i, v) in self.hover_scale.iter_mut().enumerate() {
            v.set(if index == Some(i) { 1. } else { 0. }, now, 110, reduced);
        }
        if let Some(i) = index {
            self.selected = i;
            if !same_label {
                self.label_parts = [Scalar::default(); 4];
            }
            self.label = Some(i);
        }
        for (i, v) in self.label_parts.iter_mut().enumerate() {
            v.set(
                if index.is_some() { 1. } else { 0. },
                now + if index.is_some() && !same_label && !reduced && !self.whole_word {
                    i as u64 * 25
                } else {
                    0
                },
                if reduced {
                    65
                } else if index.is_some() {
                    if self.whole_word { 130 } else { 180 }
                } else {
                    75
                },
                false,
            );
        }
    }
    pub fn leave(&mut self, now: u64) {
        self.leave_at = Some(now + 90);
    }
    pub fn retain_hover(&mut self) {
        self.leave_at = None;
    }
    pub fn wheel(&mut self, delta: f32, now: u64, reduced: bool) {
        if !self.overflow() || delta == 0. || self.press.is_some() {
            return;
        }
        if self
            .wheel_last
            .is_none_or(|last| now.saturating_sub(last) > QUIET_MS)
        {
            self.wheel_sum = 0.;
            self.wheel_locked = false;
        }
        self.wheel_last = Some(now);
        if self.wheel_locked {
            return;
        }
        self.hover(None, now, reduced);
        if self.wheel_sum.signum() != delta.signum() {
            self.wheel_sum = 0.;
        }
        self.wheel_sum += delta;
        if self.wheel_sum.abs() >= 44. {
            self.wheel_locked = true;
            let next = (self.index as isize + delta.signum() as isize)
                .clamp(0, self.max_index() as isize) as usize;
            if next == self.index {
                self.target = if reduced {
                    -self.offset_at(self.index)
                } else {
                    self.resist(-self.offset_at(self.index) - delta.signum() * 30.)
                };
            } else {
                self.snap(next, reduced);
            }
        } else if !reduced {
            self.target = self.resist(-self.offset_at(self.index) - self.wheel_sum / 44. * 15.);
        }
    }
    fn resist(&self, y: f32) -> f32 {
        let low = -self.max_offset();
        if y > 0. {
            12. * (1. - (-y / 50.).exp())
        } else if y < low {
            low - 12. * (1. - (-(low - y) / 50.).exp())
        } else {
            y
        }
    }
    fn snap(&mut self, index: usize, reduced: bool) {
        self.index = index.min(self.max_index());
        self.target = -self.offset_at(self.index);
        if reduced {
            self.y = self.target;
            self.velocity = 0.;
        }
    }
    pub fn press(&mut self, y: f32) {
        if !self.overflow() {
            return;
        }
        self.wheel_last = None;
        self.velocity = 0.;
        self.press = Some(Press {
            start: y,
            base_y: self.y,
            base_index: self.index,
            dragging: false,
        });
    }
    pub fn press_item(&mut self, index: usize, y: f32, now: u64) {
        if self.can_click(now) && self.hit_span(index).is_some() {
            self.press(y);
            self.pressed = Some(index);
        }
    }
    pub fn drag(&mut self, y: f32, now: u64, reduced: bool) {
        let Some(mut p) = self.press else {
            return;
        };
        let delta = y - p.start;
        if delta.abs() >= 6. && !p.dragging {
            p.dragging = true;
            self.pressed = None;
            self.hover(None, now, reduced);
        }
        if p.dragging && !reduced {
            self.y = self.resist(p.base_y + delta.signum() * (delta.abs() - 6.).max(0.));
            self.target = self.y;
            self.velocity = 0.;
        }
        self.press = Some(p);
    }
    pub fn release(&mut self, y: f32, now: u64, reduced: bool) {
        self.pressed = None;
        let Some(p) = self.press.take() else {
            return;
        };
        if p.dragging {
            self.blocked_until = now + 320;
            let delta = y - p.start;
            let steps = if delta.abs() < 18. {
                0
            } else {
                1 + ((delta.abs() - 18.) / PITCH).floor() as isize
            };
            self.snap(
                (p.base_index as isize - delta.signum() as isize * steps)
                    .clamp(0, self.max_index() as isize) as usize,
                reduced,
            );
        } else {
            self.snap(p.base_index, reduced);
        }
    }
    pub fn cancel(&mut self, now: u64, reduced: bool) {
        self.pressed = None;
        if let Some(p) = self.press.take() {
            if p.dragging {
                self.blocked_until = now + 320;
            }
            self.snap(p.base_index, reduced);
        }
        self.wheel_last = None;
        self.snap(self.index, reduced);
    }
    pub fn keyboard(&mut self, key: &str, now: u64, reduced: bool) -> bool {
        let page = (self.viewport / PITCH).floor().max(1.) as usize;
        let next = match key {
            "up" => self.selected.saturating_sub(1),
            "down" => (self.selected + 1).min(self.entries.len().saturating_sub(1)),
            "home" => 0,
            "end" => self.entries.len().saturating_sub(1),
            "pageup" => self.selected.saturating_sub(page),
            "pagedown" => (self.selected + page).min(self.entries.len().saturating_sub(1)),
            "escape" => {
                self.cancel(now, reduced);
                self.hover(None, now, reduced);
                return true;
            }
            _ => return false,
        };
        self.cancel(now, reduced);
        let center = self.row_y(next) + ROW_CENTER;
        let top = if self.hidden_above() { 8. } else { 0. };
        let bottom = if self.hidden_below() { self.viewport - 44. } else { self.viewport };
        if center - HOVER_BUTTON * 0.5 < top {
            self.snap(next.saturating_sub(1), reduced);
        } else if center + HOVER_BUTTON * 0.5 > bottom {
            let offset = ROW_TOP + next as f32 * PITCH + ROW_CENTER + HOVER_BUTTON * 0.5 + 44. - self.viewport;
            self.snap((offset.max(0.) / PITCH).ceil() as usize, reduced);
        }
        self.selected = next;
        self.hover(Some(next), now, reduced);
        true
    }
    pub fn tick(&mut self, now: u64, reduced: bool) {
        if reduced && !self.reduced {
            for value in &mut self.entries {
                value.retime(now, 70);
            }
            for value in &mut self.label_parts {
                value.retime(now, 65);
            }
            for (i, value) in self.hover_scale.iter_mut().enumerate() {
                value.set(if self.hovered == Some(i) { 1. } else { 0. }, now, 0, true);
            }
        }
        self.reduced = reduced;
        if self.leave_at.is_some_and(|at| now >= at) {
            self.hover(None, now, reduced);
        }
        if self.wheel_last.is_some_and(|at| now >= at + QUIET_MS) {
            self.wheel_last = None;
            self.snap(self.index, reduced);
        }
        let dt = (now.saturating_sub(self.last_tick) as f32 / 1000.).clamp(0., 0.025);
        self.last_tick = now;
        if !self.press.is_some_and(|p| p.dragging) {
            if reduced {
                self.y = self.target;
                self.velocity = 0.;
            } else {
                let old = self.y;
                self.velocity += (560. * (self.target - self.y) - 46. * self.velocity) * dt;
                self.y += self.velocity * dt;
                if (old - self.target) * (self.y - self.target) < 0.
                    || (self.y - self.target).abs() < 0.35 && self.velocity.abs() < 5.
                {
                    self.y = self.target;
                    self.velocity = 0.;
                }
            }
        }
        if self.hovered.is_none() && self.label_parts.iter().all(|v| v.sample(now) <= 0.001) {
            self.label = None;
        }
    }
    pub fn animating(&self, now: u64) -> bool {
        self.entries
            .iter()
            .chain(&self.hover_scale)
            .chain(&self.label_parts)
            .any(|v| v.moving(now))
            || self.leave_at.is_some()
            || self.wheel_last.is_some()
            || self.velocity.abs() >= 5.
            || (self.y - self.target).abs() >= 0.35
    }
    pub fn mask_alpha(&self, y: f32) -> f32 {
        if y < 0. || y > self.viewport { return 0.; }
        if self.hidden_above() && y < 8. { return (y / 8.).clamp(0., 1.); }
        if !self.hidden_below() || y <= self.viewport - 44. { 1. }
        else if y <= self.viewport - 34. { 1. - (y - (self.viewport - 44.)) * 0.065 }
        else { (0.35 * (self.viewport - 8. - y) / 26.).clamp(0., 0.35) }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_reversal_preserves_each_visible_entry_and_does_not_replay_on_hover() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        let a = p.entry(2, 130);
        p.show(false, 130, false);
        assert_eq!(p.entry(2, 130), a);
        let b = p.entry(2, 160);
        p.show(true, 160, false);
        assert_eq!(p.entry(2, 160), b);
        p.hover(Some(1), 200, false);
        assert_eq!(p.entry(2, 400), 1.);
        p.tick(500, false);
        assert!(!p.animating(500));
    }
    #[test]
    fn names_survive_unicode_and_same_target_reentry_without_splitting_sequences() {
        assert_eq!(name_parts("粘贴下载").len(), 4);
        assert_eq!(name_parts("猫👩‍💻"), vec!["猫".to_owned(), "👩‍💻".to_owned()]);
        for label in ["Paste URL", "猫️", "猫́", "👩‍💻", "一二三四五"] {
            assert_eq!(name_parts(label), vec![label.to_owned()]);
        }
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        p.hover(Some(0), 300, false);
        p.hover(None, 390, false);
        let a = p.label_alpha(0, 410);
        p.hover(Some(0), 410, false);
        assert_eq!(p.label_alpha(0, 410), a);
        p.tick(700, false);
        assert_eq!(p.label, Some(0));
    }
    #[test]
    fn wheel_has_a_threshold_and_one_step_per_gesture_and_releases_at_quiet() {
        let mut p = ToolbarPresentation::new(6);
        p.show(true, 0, true);
        p.wheel(43., 100, true);
        assert_eq!(p.index, 0);
        p.wheel(1., 110, true);
        assert_eq!(p.index, 1);
        p.wheel(150., 130, true);
        assert_eq!(p.index, 1);
        p.tick(301, true);
        p.wheel(44., 302, true);
        assert_eq!(p.index, 1);
        assert_eq!(p.y, -26.);
        assert_eq!(p.mask_alpha(176.), 1.);
        p.snap(0, true);
        assert_eq!(p.mask_alpha(140.), 1.);
        assert!((p.mask_alpha(150.) - 0.35).abs() < 0.001);
        assert_eq!(p.mask_alpha(176.), 0.);
    }
    #[test]
    fn drag_slop_threshold_cancellation_and_click_suppression() {
        let mut p = ToolbarPresentation::new(6);
        p.show(true, 0, false);
        p.press_item(0, 100., 99);
        assert_eq!(p.pressed, Some(0));
        p.drag(95., 100, false);
        p.release(95., 110, false);
        assert_eq!(p.pressed, None);
        assert_eq!(p.index, 0);
        p.press(100.);
        p.drag(82., 120, false);
        p.release(82., 130, false);
        assert_eq!(p.index, 1);
        assert!(!p.can_click(200));
        p.press(100.);
        p.drag(50., 220, false);
        p.cancel(230, true);
        assert_eq!(p.index, 1);
        p.tick(600, true);
        assert!(p.can_click(600));
    }
    #[test]
    fn reduced_motion_fades_together_and_stops_at_rest() {
        let mut p = ToolbarPresentation::new(4);
        p.show(true, 10, true);
        assert_eq!(p.entry(0, 40), p.entry(3, 40));
        assert_eq!(p.entry(3, 80), 1.);
        p.hover(Some(0), 100, true);
        assert_eq!(p.label_alpha(0, 130), p.label_alpha(3, 130));
        p.tick(200, true);
        assert!(!p.animating(200));
        assert!(!p.overflow());
        assert_eq!(p.mask_alpha(176.), 1.);
    }
    #[test]
    fn content_end_is_reachable_without_an_extra_empty_pitch() {
        for count in [4, 5, 6, 7, 10] {
            let mut p = ToolbarPresentation::new(count);
            p.show(true, 0, true);
            p.keyboard("end", 100, true);
            let bottom = p.row_y(count - 1) + ROW_CENTER + HOVER_BUTTON * 0.5;
            if count >= 6 {
                assert!((p.viewport - bottom - END_PADDING).abs() < 0.001);
            } else { assert_eq!(p.y, 0.); }
            assert!(p.hit_span(count - 1).is_some());
            assert!(!p.hidden_below());
            assert_eq!(p.mask_alpha(bottom), 1.);
            p.keyboard("home", 200, true);
            assert_eq!(p.y, 0.);
        }
    }
    #[test]
    fn hover_grows_only_the_target_and_reverses_from_its_visible_size() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        p.hover(Some(0), 300, false);
        assert_eq!(p.scale(0, 300), 1.);
        assert!(p.label_alpha(0, 301) > 0.);
        let size = p.scale(0, 340);
        p.hover(Some(1), 340, false);
        assert_eq!(p.scale(0, 340), size);
        assert_eq!(p.scale(2, 500), 1.);
        assert!((BUTTON * p.scale(1, 500) - 36.).abs() < 0.001);
        p.hover(Some(0), 380, false);
        p.tick(700, false);
        assert!(!p.animating(700));
    }
}
