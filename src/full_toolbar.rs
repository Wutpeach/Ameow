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
pub const ENTRY_FULLNESS: f32 = 0.92;
pub const ENTRY_MS: u64 = 360;
pub const ENTRY_STAGGER_MS: u64 = 40;
pub const DRAW_TOP: f32 = 16.;
pub const ENTRY_MASK: f32 = 12.;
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
    pub fn from_tool(tool: ameow_next::desktop_preferences::Tool) -> Self {
        use ameow_next::desktop_preferences::Tool;
        match tool { Tool::Folder => Self::Folder, Tool::Screenshot => Self::Screenshot, Tool::Recording => Self::Recording, Tool::Notes => Self::Notes, Tool::Settings => Self::Settings }
    }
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
            (Self::Notes, false) => "便签",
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
            Self::Notes => "icons/tool-notes.svg",
            Self::Screenshot => "icons/tool-screenshot.svg",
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
#[derive(Clone, Copy, Default)]
struct Entry {
    from: f32,
    target: f32,
    y_from: f32,
    y_target: f32,
    at: u64,
    duration: u64,
    solid_entry: bool,
}
impl Entry {
    fn eased(&self, now: u64) -> f32 {
        let t = if self.duration == 0 { 1. } else {
            (now.saturating_sub(self.at) as f32 / self.duration as f32).clamp(0., 1.)
        };
        1. - (1. - t).powi(3)
    }
    fn sample(&self, now: u64) -> f32 {
        if self.solid_entry { return if now <= self.at { 0. } else { 1. }; }
        self.from + (self.target - self.from) * self.eased(now)
    }
    fn y(&self, now: u64) -> f32 {
        self.y_from + (self.y_target - self.y_from) * self.eased(now)
    }
    fn set(&mut self, open: bool, now: u64, delay: u64, reduced: bool, fresh_y: Option<f32>) {
        if !open && reduced { *self = Self::default(); return; }
        let target = if open { 1. } else { 0. };
        if self.target == target { return; }
        self.y_from = if reduced { 0. } else { fresh_y.unwrap_or_else(|| self.y(now)) };
        self.y_target = if reduced || open { 0. } else { 4. };
        self.from = self.sample(now);
        self.target = target;
        self.at = now + delay;
        self.duration = if reduced { 70 } else if open { ENTRY_MS } else { 100 };
        self.solid_entry = open && !reduced && self.from == 0.;
    }
    fn retime(&mut self, now: u64, duration: u64) {
        self.from = self.sample(now);
        self.y_from = 0.;
        self.y_target = 0.;
        self.at = now;
        self.duration = duration;
        self.solid_entry = false;
    }
    fn moving(&self, now: u64) -> bool {
        (self.from != self.target || self.y_from != self.y_target) && now < self.at.saturating_add(self.duration)
    }
}
pub struct ToolbarPresentation {
    open: bool,
    entries: Vec<Entry>,
    hover_scale: Vec<Scalar>,
    press_amount: Vec<Scalar>,
    edge_fade: [Scalar; 2],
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
            entries: vec![Entry::default(); count],
            hover_scale: vec![Scalar::default(); count],
            press_amount: vec![Scalar::default(); count],
            edge_fade: [Scalar::default(); 2],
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
        let visible_count = self.entries.len().min(((self.viewport - ROW_TOP - ROW_CENTER) / PITCH).floor().max(0.) as usize + 1);
        let fresh_y = (open && fresh && !reduced).then(||
            -(ROW_TOP + visible_count.saturating_sub(1) as f32 * PITCH + ROW_CENTER + DRAW_TOP + DRAW_WIDTH * 0.5));
        for (i, value) in self.entries.iter_mut().enumerate() {
            let delay = if open && fresh && !reduced {
                // Lower rows lead so the long slide never crosses another button.
                visible_count.saturating_sub(i + 1) as u64 * ENTRY_STAGGER_MS
            } else {
                0
            };
            value.set(open, now, delay, reduced, fresh_y);
        }
        if !open {
            self.cancel(now, reduced);
            self.hover(None, now, reduced);
            if reduced {
                self.label = None;
                self.label_parts = [Scalar::default(); 4];
            }
        }
    }
    pub fn visible(&self, now: u64) -> bool {
        !self.entries.is_empty() && (self.open || self.entries.iter().any(|v| v.sample(now) > 0.001))
    }
    pub fn entry(&self, i: usize, now: u64) -> f32 {
        self.entries.get(i).map_or(0., |entry| entry.sample(now))
    }
    pub fn entry_y(&self, i: usize, now: u64) -> f32 {
        if self.reduced { 0. } else { self.entries.get(i).map_or(0., |entry| entry.y(now)) }
    }
    pub fn presented_row_y(&self, i: usize, now: u64) -> f32 {
        self.row_y(i) + self.entry_y(i, now)
    }
    pub fn scale(&self, i: usize, now: u64) -> f32 {
        1. + (HOVER_BUTTON / BUTTON - 1.) * self.hover_scale.get(i).map_or(0., |value| value.sample(now))
    }
    pub fn label_alpha(&self, part: usize, now: u64) -> f32 {
        self.label_parts[part.min(3)].sample(now)
    }
    pub fn press_amount(&self, index: usize, now: u64) -> f32 {
        self.press_amount.get(index).map_or(0., |value| value.sample(now))
    }
    pub fn set_pressed(&mut self, index: Option<usize>, now: u64, reduced: bool) {
        self.pressed = index;
        for (i, value) in self.press_amount.iter_mut().enumerate() {
            value.set(if index == Some(i) { 1. } else { 0. }, now,
                if reduced { 65 } else if index.is_some() { 80 } else { 110 }, false);
        }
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
    pub fn edge_strengths(&self, now: u64) -> [f32; 2] {
        if self.reduced { self.edge_fade.map(|v| v.sample(now)) } else { self.edge_targets() }
    }
    fn edge_targets(&self) -> [f32; 2] {
        [-self.y, self.max_offset() + self.y].map(|distance| {
            let t = (distance / PITCH).clamp(0., 1.);
            t * t * (3. - 2. * t)
        })
    }
    pub fn hit_span(&self, index: usize, now: u64) -> Option<[f32; 2]> {
        if self.entry(index, now) <= 0.05 { return None; }
        let row = self.row_y(index);
        let [above, below] = self.edge_strengths(now);
        let travel = self.entry_y(index, now);
        let mut top = row.max(above) + travel;
        let mut bottom = (row + PITCH).min(self.viewport - 8. * below) + travel;
        let center = self.presented_row_y(index, now) + ROW_CENTER;
        if index > 0 && self.entry_y(index - 1, now) != travel && self.entry(index - 1, now) > 0.05 {
            top = top.max((center + self.presented_row_y(index - 1, now) + ROW_CENTER) * 0.5);
        }
        if index + 1 < self.entries.len() && self.entry_y(index + 1, now) != travel && self.entry(index + 1, now) > 0.05 {
            bottom = bottom.min((center + self.presented_row_y(index + 1, now) + ROW_CENTER) * 0.5);
        }
        top = top.max(-DRAW_TOP);
        bottom = bottom.min(self.viewport);
        (bottom > top && self.mask_alpha(row + ROW_CENTER, now) > 0.05).then_some([top, bottom])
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
                && self.hit_span(*i, now).is_some()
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
        self.set_pressed(None, now, self.reduced);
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
        if self.can_click(now) && self.hit_span(index, now).is_some() {
            self.press(y);
            self.set_pressed(Some(index), now, self.reduced);
        }
    }
    pub fn drag(&mut self, y: f32, now: u64, reduced: bool) {
        let Some(mut p) = self.press else {
            return;
        };
        let delta = y - p.start;
        if delta.abs() >= 6. && !p.dragging {
            p.dragging = true;
            self.set_pressed(None, now, reduced);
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
        self.set_pressed(None, now, reduced);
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
        self.set_pressed(None, now, reduced);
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
        if self.entries.is_empty() { return false; }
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
        let [above, below] = self.edge_strengths(now);
        let top = 8. * above;
        let bottom = self.viewport - 44. * below;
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
            self.edge_fade = self.edge_strengths(now).map(Scalar::new);
            for value in &mut self.entries {
                if self.open { value.retime(now, 70); } else { *value = Entry::default(); }
            }
            if !self.open { self.label = None; self.label_parts = [Scalar::default(); 4]; }
            for value in &mut self.label_parts {
                value.retime(now, 65);
            }
            for (i, value) in self.hover_scale.iter_mut().enumerate() {
                value.set(if self.hovered == Some(i) { 1. } else { 0. }, now, 0, true);
            }
            for value in &mut self.press_amount { value.retime(now, 65); }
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
        let targets = self.edge_targets();
        for (edge, target) in self.edge_fade.iter_mut().zip(targets) {
            edge.set(target, now, 65, !reduced);
        }
    }
    pub fn animating(&self, now: u64) -> bool {
        self.entries.iter().any(|v| v.moving(now))
            || self.hover_scale.iter()
            .chain(&self.press_amount)
            .chain(&self.edge_fade)
            .chain(&self.label_parts)
            .any(|v| v.moving(now))
            || self.leave_at.is_some()
            || self.wheel_last.is_some()
            || self.velocity.abs() >= 5.
            || (self.y - self.target).abs() >= 0.35
    }
    pub fn mask_alpha(&self, y: f32, now: u64) -> f32 {
        viewport_mask(y, self.viewport, self.edge_strengths(now))
    }

}
pub fn entry_top_mask(y: f32) -> f32 {
    ((y + DRAW_TOP) / ENTRY_MASK).clamp(0., 1.)
}
pub fn viewport_mask(y: f32, viewport: f32, [above, below]: [f32; 2]) -> f32 {
    if y < 0. || y > viewport { return 0.; }
    let top = (y / 8.).clamp(0., 1.);
    let bottom = if y <= viewport - 44. { 1. }
        else if y <= viewport - 34. { 1. - (y - (viewport - 44.)) * 0.065 }
        else { (0.35 * (viewport - 8. - y) / 26.).clamp(0., 0.35) };
    (1. - above * (1. - top)) * (1. - below * (1. - bottom))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entry_mask_is_fixed_in_space_and_clear_of_the_settled_first_carrier() {
        assert_eq!(entry_top_mask(-16.), 0.);
        assert_eq!(entry_top_mask(-10.), 0.5);
        assert_eq!(entry_top_mask(-4.), 1.);
        assert_eq!(entry_top_mask(ROW_TOP + ROW_CENTER - DRAW_WIDTH * 0.5), 1.);
        let mut toolbar = ToolbarPresentation::new(5);
        toolbar.show(true, 0, false);
        for now in [20, 120, 320, 520] {
            assert_eq!(toolbar.entry(4, now), 1.);
        }
    }
    #[test]
    fn empty_external_pool_has_no_visible_or_keyboard_target() {
        let mut toolbar = ToolbarPresentation::new(0);
        toolbar.show(true, 0, false);
        assert!(!toolbar.visible(400));
        assert!(!toolbar.keyboard("down", 400, false));
        assert_eq!(toolbar.hit_span(0, 400), None);
        assert_eq!(toolbar.max_offset(), 0.);
    }
    #[test]
    fn entry_slides_down_from_each_endpoint_and_reverses_without_a_jump() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        assert_eq!(p.entry_y(0, 0), -195.);
        assert_eq!(p.entry(0, 250), 1.);
        assert_eq!(p.entry_y(0, 250), -82.265625);
        assert_eq!(p.entry(0, 340), 1.);
        assert_eq!(p.entry_y(0, 340), -24.375);
        let y = p.entry_y(0, 340);
        let alpha = p.entry(0, 340);
        p.show(false, 340, false);
        assert_eq!(p.entry_y(0, 340), y);
        assert_eq!(p.entry(0, 340), alpha);
        let y = p.entry_y(0, 370);
        let alpha = p.entry(0, 370);
        p.show(true, 370, false);
        assert_eq!(p.entry_y(0, 370), y);
        assert_eq!(p.entry(0, 370), alpha);
        assert!(p.entry(0, 410) > alpha && p.entry(0, 410) < 1.);
        p.tick(800, false);
        assert_eq!(p.entry_y(0, 800), 0.);
        assert!(!p.animating(800));
        p.show(false, 800, false);
        assert_eq!(p.entry_y(0, 900), 4.);
        assert!(!p.visible(900));
        p.show(true, 950, true);
        for i in 0..7 { assert_eq!(p.entry_y(i, 980), 0.); }
        p.show(false, 1000, true);
        assert!(!p.visible(1000));
    }
    #[test]
    fn ordinary_entry_is_solid_only_after_each_stagger_and_decelerates() {
        let mut p = ToolbarPresentation::new(5);
        p.show(true, 100, false);
        for i in 0..5 {
            let start = 100 + (4 - i) as u64 * 40;
            assert_eq!(p.entry(i, start), 0.);
            assert!(p.hit_span(i, start).is_none());
            assert_eq!(p.entry_y(i, start), -195.);
            for elapsed in [1, 90, 180, 270, 360, 500] {
                assert_eq!(p.entry(i, start + elapsed), 1.);
            }
            let y: Vec<_> = [0, 90, 180, 270, 360].map(|t| p.entry_y(i, start + t)).into();
            let steps: Vec<_> = y.windows(2).map(|pair| pair[1] - pair[0]).collect();
            assert!(steps.windows(2).all(|pair| pair[0] > pair[1] && pair[1] > 0.));
            assert_eq!(y[4], 0.);
        }
        p.show(false, 800, false);
        assert_eq!(p.entry(0, 850), 0.125);
        assert_eq!(p.entry(0, 900), 0.);
        assert!(p.hit_span(0, 900).is_none());
    }
    #[test]
    fn sliding_hits_follow_visible_rows_without_overlapping_neighbors() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        assert!(p.hit_span(0, 0).is_none());
        for now in (320..620).step_by(20) {
            let first = p.hit_span(0, now).unwrap();
            let visible_top = (p.presented_row_y(0, now) + ROW_CENTER - BUTTON * 0.5).max(-DRAW_TOP);
            assert!(first[0] <= visible_top && first[1] > visible_top);
            for i in 0..6 {
                if let (Some(a),Some(b)) = (p.hit_span(i, now),p.hit_span(i + 1, now)) {
                    assert!(a[1] <= b[0]);
                }
            }
            assert!(p.hit_span(5, now).is_none());
        }
        p.keyboard("end", 700, true); p.tick(770, true);
        assert_eq!(p.y,-60.);
        assert!(p.hit_span(6, 770).is_some());
        p.keyboard("home", 800, true); p.tick(900, true);
        assert_eq!(p.hit_span(0, 900), Some([ROW_TOP, ROW_TOP + PITCH]));
    }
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
        assert_eq!(p.entry(2, 700), 1.);
        p.tick(700, false);
        assert!(!p.animating(700));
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
        assert_eq!(p.mask_alpha(176., 400), 1.);
        p.snap(0, true);
        p.tick(401, true);
        assert_eq!(p.mask_alpha(140., 500), 1.);
        assert!((p.mask_alpha(150., 500) - (1. - p.edge_targets()[1] * 0.65)).abs() < 0.001);
        assert_eq!(p.mask_alpha(176., 500), 1. - p.edge_targets()[1]);
    }
    #[test]
    fn drag_slop_threshold_cancellation_and_click_suppression() {
        let mut p = ToolbarPresentation::new(6);
        p.show(true, 0, false);
        p.press_item(4, 100., 99);
        assert_eq!(p.pressed, Some(4));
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
        assert_eq!(p.mask_alpha(176., 200), 1.);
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
            assert!(p.hit_span(count - 1, 200).is_some());
            assert_eq!(p.y, -p.max_offset());
            assert_eq!(p.mask_alpha(bottom, 200), 1.);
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
    #[test]
    fn press_release_retarget_and_cancel_continue_and_stop_without_blocking_actions() {
        let mut p = ToolbarPresentation::new(4);
        p.show(true, 0, false);
        p.tick(300, false);
        p.press_item(0, 100., 300);
        let held = p.press_amount(0, 330);
        assert!(held > 0. && held < 1.);
        p.release(100., 330, false);
        assert_eq!(p.press_amount(0, 330), held);
        assert!(p.can_click(330));
        let returning = p.press_amount(0, 350);
        p.press_item(0, 100., 350);
        assert_eq!(p.press_amount(0, 350), returning);
        p.set_pressed(Some(1), 370, false);
        assert!(p.press_amount(0, 370) > 0.);
        assert_eq!(p.press_amount(1, 370), 0.);
        p.leave(390);
        assert_eq!(p.pressed, None);
        p.tick(600, false);
        assert_eq!(p.press_amount(0, 600), 0.);
        assert_eq!(p.press_amount(1, 600), 0.);
        assert!(!p.animating(600));
    }
    #[test]
    fn masks_recede_before_both_endpoints_and_reverse_without_a_boundary_jump() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        let mut prior = 0.;
        for remaining in (0..=34).rev() {
            p.y = -p.max_offset() + remaining as f32;
            let alpha = p.mask_alpha(176., 300);
            assert!(alpha >= prior);
            assert!(alpha - prior < 0.05);
            prior = alpha;
        }
        assert_eq!(prior, 1.);
        assert!(p.hit_span(6, 300).is_some());
        assert!(p.hit_span(0, 300).is_none());
        for remaining in [0.1, 1., 8., 17., 33., 34.] {
            p.y = -p.max_offset() + remaining;
            let bottom = p.mask_alpha(176., 300);
            p.y = -remaining;
            assert!((p.mask_alpha(0., 300) - bottom).abs() < 0.00001);
        }
        p.y = -p.max_offset() + 0.001;
        assert!(p.mask_alpha(176., 300) > 0.999);
        p.y = -p.max_offset() - 1.;
        assert_eq!(p.mask_alpha(176., 300), 1.);
    }
    #[test]
    fn reduced_masks_fade_after_a_snap_reverse_from_the_sample_and_stop() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        p.tick(300, true);
        p.keyboard("end", 400, true);
        p.tick(400, true);
        let before = p.mask_alpha(176., 400);
        let middle = p.mask_alpha(176., 425);
        assert!(middle > before && middle < 1.);
        p.keyboard("home", 425, true);
        p.tick(425, true);
        assert_eq!(p.mask_alpha(176., 425), middle);
        assert!(p.mask_alpha(176., 450) < middle);
        p.tick(600, true);
        assert_eq!(p.mask_alpha(176., 600), 0.);
        assert_eq!(p.mask_alpha(0., 600), 1.);
        assert!(!p.animating(600));
    }
    #[test]
    fn entrance_is_clipped_above_the_viewport_and_staggers_without_crossing_rows() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        assert_eq!(p.entry(0, 0), 0.);
        assert_eq!(p.entry(0, 160), 0.);
        assert_eq!(p.entry(4, 1), 1.);
        for now in 0..=520 {
            for i in 0..4 {
                assert!(p.presented_row_y(i + 1, now) - p.presented_row_y(i, now) >= PITCH - 0.001);
            }
            for i in 0..5 {
                if p.presented_row_y(i, now) + ROW_CENTER + DRAW_WIDTH * 0.5 <= -DRAW_TOP {
                    assert!(p.hit_span(i, now).is_none());
                }
            }
        }
        for i in 0..5 { assert_eq!(p.entry(i, 520), 1.); }
        assert!(p.can_click(90));
        p.hover(Some(0), 610, false);
        p.wheel(44., 620, false);
        for i in 0..7 { assert_eq!(p.entry(i, 620), 1.); }
    }
    #[test]
    fn entrance_reverses_from_each_sample_and_reduced_cancels_remaining_stagger() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, false);
        let opening: Vec<_> = (0..7).map(|i|p.entry(i, 250)).collect();
        p.show(false, 250, false);
        for i in 0..7 { assert_eq!(p.entry(i, 250), opening[i]); }
        let closing: Vec<_> = (0..7).map(|i|p.entry(i, 285)).collect();
        p.show(true, 285, false);
        for i in 0..7 { assert_eq!(p.entry(i, 285), closing[i]); }
        p.tick(300, true);
        p.tick(370, true);
        for i in 0..7 { assert_eq!(p.entry(i, 370), 1.); }
        assert!(!p.animating(370));
    }
    #[test]
    fn reduced_collapse_clears_tools_and_names_before_the_compact_terminal_pose() {
        let mut p = ToolbarPresentation::default();
        p.show(true, 0, true);
        p.hover(Some(0), 100, true);
        p.show(false, 200, true);
        assert!(!p.visible(200));
        assert_eq!(p.label, None);
        for i in 0..7 { assert_eq!(p.entry(i, 200), 0.); }
        p.show(true, 230, true);
        assert_eq!(p.entry(0, 230), p.entry(6, 230));
        p.show(false, 250, false);
        p.tick(260, true);
        assert!(!p.visible(260));
    }
}
