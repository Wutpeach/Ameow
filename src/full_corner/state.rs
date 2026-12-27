pub const ORIGIN: [f32; 2] = [178., 178.];
use ameow_next::cat_appearance::CatAppearance;
pub const BUTTON: f32 = 34.;
pub const CAT_SIZE: f32 = 28.;
const DWELL_MS: u64 = 115;
const GRACE_MS: u64 = 145;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Trigger,
    Action(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntryPose {
    pub index: usize,
    pub center: [f32; 2],
    pub scale: f32,
    pub alpha: f32,
    pub operable: bool,
}
impl EntryPose {
    pub fn hit_rect(self) -> Option<[f32; 4]> {
        self.operable.then_some([
            self.center[0] - BUTTON / 2.,
            self.center[1] - BUTTON / 2.,
            BUTTON,
            BUTTON,
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatPose {
    pub gaze: [f32; 2],
    pub attention: f32,
    pub blink: f32,
    pub ear: f32,
    pub right_ear: bool,
    pub nod: f32,
    pub entry_progress: f32,
}
impl Default for CatPose {
    fn default() -> Self {
        Self {
            gaze: [0.; 2],
            attention: 0.,
            blink: 0.,
            ear: 0.,
            right_ear: false,
            nod: 0.,
            entry_progress: 1.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Fan {
    from: f32,
    velocity: f32,
    open: bool,
    at: u64,
}
impl Fan {
    fn closed() -> Self {
        Self {
            from: 0.,
            velocity: 0.,
            open: false,
            at: 0,
        }
    }
    fn duration(self) -> u64 {
        if self.open { 420 } else { 280 }
    }
    fn moving(self, now: u64) -> bool {
        now.saturating_sub(self.at) < self.duration()
            && (self.from != if self.open { 1. } else { 0. } || self.velocity != 0.)
    }
    fn sample(self, now: u64) -> (f32, f32) {
        let target = if self.open { 1. } else { 0. };
        if !self.moving(now) {
            return (target, 0.);
        }
        let t = now.saturating_sub(self.at) as f32 / 1000.;
        let (k, damping): (f32, f32) = if self.open { (490., 35.) } else { (840., 50.) };
        let decay = damping * 0.5;
        let frequency = (k - decay * decay).sqrt();
        let a = self.from - target;
        let b = (self.velocity + decay * a) / frequency;
        let (sin, cos) = (frequency * t).sin_cos();
        let envelope = (-decay * t).exp();
        let displacement = a * cos + b * sin;
        (
            target + envelope * displacement,
            envelope * ((b * frequency * cos - a * frequency * sin) - decay * displacement),
        )
    }
    fn set(&mut self, open: bool, now: u64, reduced: bool) {
        if reduced {
            *self = Self {
                from: if open { 1. } else { 0. },
                velocity: 0.,
                open,
                at: now,
            };
        } else if open != self.open {
            let (from, velocity) = self.sample(now);
            *self = Self {
                from,
                velocity,
                open,
                at: now,
            };
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Gaze {
    from: [f32; 3],
    to: [f32; 3],
    at: u64,
}
impl Gaze {
    fn moving(self, now: u64) -> bool {
        self.from != self.to && now.saturating_sub(self.at) < 280
    }
    fn sample(self, now: u64) -> [f32; 3] {
        let t = (now.saturating_sub(self.at) as f32 / 280.).min(1.);
        let amount = if t >= 1. {
            1.
        } else {
            (1. - (-4. * t).exp()) / (1. - (-4_f32).exp())
        };
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * amount)
    }
    fn set(&mut self, to: [f32; 3], now: u64, reduced: bool) {
        if reduced {
            *self = Self::default();
        } else if self.to != to {
            *self = Self {
                from: self.sample(now),
                to,
                at: now,
            };
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Expression {
    Blink(u64),
    Ear(u64, bool),
}
impl Expression {
    fn end(self) -> u64 {
        match self {
            Self::Blink(at) => at.saturating_add(305),
            Self::Ear(at, _) => at.saturating_add(620),
        }
    }
}

#[derive(Debug)]
pub struct CornerPresentation {
    appearance: CatAppearance,
    entry_at: Option<u64>,
    count: usize,
    presented: bool,
    available: bool,
    reduced: bool,
    fan: Fan,
    gaze: Gaze,
    arm: Option<u64>,
    leave: Option<u64>,
    idle: Option<u64>,
    expression: Option<Expression>,
    acts: u32,
    random: u64,
    hot: Option<Target>,
    focused: Option<Target>,
    latched: bool,
    locked: bool,
}
impl CornerPresentation {
    pub fn new(count: usize) -> Self {
        Self {
            appearance: CatAppearance::Classic,
            entry_at: None,
            count: count.min(3),
            presented: false,
            available: false,
            reduced: false,
            fan: Fan::closed(),
            gaze: Gaze::default(),
            arm: None,
            leave: None,
            idle: None,
            expression: None,
            acts: 0,
            random: 0xa7e09e3779b9,
            hot: None,
            focused: None,
            latched: false,
            locked: false,
        }
    }
    pub fn set_appearance(&mut self, appearance: CatAppearance, now: u64, reduced: bool) {
        if self.appearance == appearance {
            return;
        }
        self.appearance = appearance;
        self.gaze = Gaze::default();
        self.expression = None;
        self.entry_at = (self.visible() && !reduced).then_some(now);
        self.idle =
            (self.visible() && !reduced && !self.crayon()).then_some(now.saturating_add(1260));
    }
    fn crayon(&self) -> bool {
        matches!(
            self.appearance,
            CatAppearance::Milk | CatAppearance::Ginger | CatAppearance::Soot
        )
    }
    fn entry_duration(&self) -> u64 {
        if self.crayon() { 344 } else { 438 }
    }
    #[cfg(test)]
    pub fn set_count(&mut self, count: usize, now: u64, reduced: bool) {
        let count = count.min(3);
        if self.count != count {
            self.count = count;
            self.reset();
            self.locked = true;
            if self.visible() && !reduced && !self.crayon() {
                self.idle = Some(now.saturating_add(1260));
            }
        }
        self.tick(now, reduced);
    }
    pub fn set_visible(&mut self, presented: bool, now: u64, reduced: bool) {
        self.tick(now, reduced);
        if self.presented == presented {
            return;
        }
        self.presented = presented;
        self.available = false;
        self.reset();
        self.locked = true;
        self.entry_at = (presented && self.count > 0 && !reduced).then_some(now);
    }
    pub fn set_available(&mut self, available: bool, now: u64, reduced: bool) {
        let available = available && self.presented;
        if !available {
            self.available = false;
            self.reset();
            self.reduced = reduced;
            return;
        }
        if !self.available {
            self.available = true;
            self.locked = true;
            if self.count > 0 && !reduced && !self.crayon() {
                self.idle = Some(now.saturating_add(1260));
            }
        }
        self.tick(now, reduced);
    }
    fn reset(&mut self) {
        self.entry_at = None;
        self.fan = Fan::closed();
        self.gaze = Gaze::default();
        self.arm = None;
        self.leave = None;
        self.idle = None;
        self.expression = None;
        self.hot = None;
        self.focused = None;
        self.latched = false;
        self.locked = false;
        self.acts = 0;
    }
    pub fn visible(&self) -> bool {
        self.presented && self.available && self.count > 0
    }
    pub fn is_open(&self) -> bool {
        self.visible() && self.fan.open
    }
    pub fn hot(&self) -> Option<Target> {
        self.hot
    }
    pub fn focused(&self) -> Option<Target> {
        self.focused
    }
    pub fn entries(&self, now: u64) -> Vec<EntryPose> {
        if !self.visible() {
            return Vec::new();
        }
        let fold = self.fan.sample(now).0;
        let t = fold.clamp(0., 1.);
        (0..self.count)
            .map(|index| {
                let q = (t - (1. - t) * index as f32 * 0.1).clamp(0., 1.);
                let spoke = match self.count {
                    1 => 45.,
                    2 => [14., 76.][index],
                    _ => [0., 45., 90.][index],
                };
                let reach = if self.count == 3 { 48. } else { 45. } * (q + (fold - 1.).max(0.));
                let spread = 0.46 + 0.54 * smooth(q);
                let angle = (45. + (spoke - 45.) * spread + (1. - q) * 6.).to_radians();
                EntryPose {
                    index,
                    center: [
                        ORIGIN[0] - reach * angle.sin(),
                        ORIGIN[1] - reach * angle.cos(),
                    ],
                    scale: 0.62 + 0.38 * q,
                    alpha: smooth((q - 0.38) / 0.48),
                    operable: self.fan.open && q > 0.87,
                }
            })
            .collect()
    }
    pub fn pointer(&mut self, local: Option<[f32; 2]>, now: u64, reduced: bool) {
        self.tick(now, reduced);
        if !self.visible() {
            return;
        }
        let local = local.filter(|p| p.iter().all(|v| v.is_finite()));
        let distance = local.map_or(f32::INFINITY, |p| distance(p, ORIGIN));
        let inside =
            local.is_some_and(|p| p[0] >= 0. && p[1] >= 0. && p[0] <= 200. && p[1] <= 200.);
        let trigger = inside && distance < BUTTON / 2.;
        let action = local.filter(|_| inside).and_then(|p| {
            self.entries(now)
                .into_iter()
                .filter(|entry| {
                    entry.hit_rect().is_some_and(|r| {
                        p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
                    })
                })
                .min_by(|a, b| {
                    distance_squared(p, a.center).total_cmp(&distance_squared(p, b.center))
                })
                .map(|e| Target::Action(e.index))
        });
        self.hot = if trigger {
            Some(Target::Trigger)
        } else {
            action
        };
        if distance > 29. {
            self.locked = false;
        }
        let zone = self.is_open() && inside && distance < 70.;
        let focused_action = matches!(self.focused, Some(Target::Action(_)));
        if local.is_some() && !zone && !trigger && !focused_action {
            self.latched = false;
        }
        if trigger || zone || action.is_some() {
            self.leave = None;
            if trigger && !self.fan.open && self.arm.is_none() && !self.locked {
                self.arm = Some(now.saturating_add(DWELL_MS));
            }
        } else {
            self.arm = None;
            if self.fan.open && !self.latched && !focused_action && self.leave.is_none() {
                self.leave = Some(now.saturating_add(GRACE_MS));
            }
        }
        let aim = local.filter(|_| inside).map_or([0.; 3], |p| {
            let nearby = ((148. - distance) / 68.).clamp(0., 1.);
            let factor = nearby / distance.max(30.);
            [
                (p[0] - ORIGIN[0]) * factor,
                (p[1] - ORIGIN[1]) * factor,
                smooth((113. - distance) / 93.).max(if self.fan.open { 0.82 } else { 0. }),
            ]
        });
        self.gaze.set(aim, now, reduced || self.crayon());
        if (self.fan.open || aim[2] > 0.6) && self.expression.take().is_some() {
            self.next_idle(now);
        }
    }
    pub fn toggle(&mut self, now: u64, reduced: bool) {
        self.tick(now, reduced);
        if !self.visible() {
            return;
        }
        if self.fan.open {
            self.close(now, reduced);
        } else {
            self.locked = false;
            self.latched = true;
            self.set_open(true, now, reduced);
        }
    }
    fn set_open(&mut self, open: bool, now: u64, reduced: bool) {
        self.arm = None;
        self.leave = None;
        self.fan.set(open, now, reduced);
        if open {
            if self.expression.take().is_some() {
                self.next_idle(now);
            }
        } else {
            self.latched = false;
            self.hot = None;
            self.gaze.set([0.; 3], now, reduced);
        }
    }
    pub fn close(&mut self, now: u64, reduced: bool) {
        self.set_open(false, now, reduced);
        self.locked = true;
        if matches!(self.focused, Some(Target::Action(_))) {
            self.focused = Some(Target::Trigger);
        }
    }
    pub fn blur(&mut self, now: u64) {
        self.reset();
        self.locked = true;
        if self.visible() && !self.reduced && !self.crayon() {
            self.idle = Some(now.saturating_add(1260));
        }
    }
    pub fn focus(&mut self, target: Option<Target>, now: u64, reduced: bool) {
        self.tick(now, reduced);
        if !self.visible() {
            return;
        }
        self.focused = target.filter(|target| match target {
            Target::Trigger => true,
            Target::Action(i) => *i < self.count,
        });
        if let Some(Target::Action(_)) = self.focused {
            self.locked = false;
            self.latched = true;
            self.set_open(true, now, true);
        } else if self.focused.is_none() {
            self.latched = false;
            self.close(now, reduced);
        }
    }
    #[cfg(test)]
    pub fn navigate(&mut self, delta: i32, now: u64, reduced: bool) -> Option<Target> {
        if !self.visible() {
            return None;
        }
        let index = match self.focused {
            Some(Target::Action(i)) => i + 1,
            _ => 0,
        };
        let next = (index as i64 + delta as i64).rem_euclid(self.count as i64 + 1) as usize;
        let target = if next == 0 {
            Target::Trigger
        } else {
            Target::Action(next - 1)
        };
        self.focus(Some(target), now, reduced);
        self.set_open(true, now, reduced);
        Some(target)
    }
    #[cfg(test)]
    pub fn activate(&mut self, index: usize, now: u64, reduced: bool) -> bool {
        if !self
            .entries(now)
            .iter()
            .any(|entry| entry.index == index && entry.operable)
        {
            return false;
        }
        self.close(now, reduced);
        true
    }
    fn next_idle(&mut self, now: u64) {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.idle = Some(now.saturating_add(3300 + self.random % 3401));
    }
    pub fn tick(&mut self, now: u64, reduced: bool) -> bool {
        let mut changed = false;
        if reduced != self.reduced {
            self.reduced = reduced;
            self.fan.set(self.fan.open, now, reduced);
            self.gaze = Gaze::default();
            self.expression = None;
            self.idle = None;
            self.entry_at = None;
            if !reduced && self.visible() && !self.crayon() {
                self.idle = Some(now.saturating_add(1260));
            }
            changed = true;
        }
        if !self.visible() {
            return changed;
        }
        if self
            .entry_at
            .is_some_and(|at| now.saturating_sub(at) >= self.entry_duration())
        {
            self.entry_at = None;
            changed = true;
        }
        if self.arm.is_some_and(|at| now >= at) {
            self.set_open(true, now, reduced);
            changed = true;
        }
        if self.leave.is_some_and(|at| now >= at) {
            self.set_open(false, now, reduced);
            changed = true;
        }
        if reduced {
            return changed;
        }
        if self
            .expression
            .is_some_and(|expression| now >= expression.end())
        {
            self.expression = None;
            self.next_idle(now);
            changed = true;
        }
        if self.idle.is_some_and(|at| now >= at) {
            self.idle = None;
            if self.fan.open || self.gaze.to[2] > 0.6 {
                self.next_idle(now);
            } else {
                self.acts = self.acts.wrapping_add(1);
                self.expression = Some(if self.acts % 3 == 2 {
                    Expression::Ear(now, self.acts % 2 != 0)
                } else {
                    Expression::Blink(now)
                });
                changed = true;
            }
        }
        changed
            || self.fan.moving(now)
            || self.gaze.moving(now)
            || self.expression.is_some()
            || self.entry_at.is_some()
    }
    pub fn pose(&self, now: u64) -> CatPose {
        if !self.visible() || self.reduced {
            return CatPose::default();
        }
        let [x, y, attention] = self.gaze.sample(now);
        let entry_progress = self.entry_at.map_or(1., |at| {
            (now.saturating_sub(at) as f32 / self.entry_duration() as f32).clamp(0., 1.)
        });
        if self.crayon() {
            return CatPose {
                entry_progress,
                ..Default::default()
            };
        }
        let mut pose = CatPose {
            gaze: [x, y],
            attention,
            entry_progress,
            ..CatPose::default()
        };
        match self.expression {
            Some(Expression::Blink(at)) => {
                let t = now.saturating_sub(at) as f32;
                pose.blink = pulse(t, 0., 82., 222.);
                pose.nod = -0.64 * pulse(t, 2., 95., 290.);
            }
            Some(Expression::Ear(at, right)) => {
                let t = now.saturating_sub(at) as f32;
                pose.ear = pulse(t, 0., 100., 260.) + 0.55 * pulse(t, 245., 332., 525.);
                pose.nod = pulse(t, 62., 225., 605.);
                pose.right_ear = right;
            }
            None => {}
        }
        pose
    }
    /// Delay from `now`; wake once after this delay, then call `tick` and reschedule.
    pub fn next_wake_ms(&self, now: u64) -> Option<u64> {
        if !self.visible() {
            return None;
        }
        let mut next = [self.arm, self.leave, self.idle]
            .into_iter()
            .flatten()
            .min();
        if self.fan.moving(now)
            || self.gaze.moving(now)
            || self.expression.is_some()
            || self.entry_at.is_some()
        {
            next = Some(next.map_or(now.saturating_add(16), |at| at.min(now.saturating_add(16))));
        }
        next.map(|at| at.saturating_sub(now).max(1))
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn pulse(t: f32, start: f32, peak: f32, end: f32) -> f32 {
    smooth((t - start) / (peak - start)) * (1. - smooth((t - peak) / (end - peak)))
}
fn distance_squared(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    distance_squared(a, b).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn visible(count: usize) -> CornerPresentation {
        let mut p = CornerPresentation::new(count);
        p.set_visible(true, 0, false);
        p.set_available(true, 0, false);
        p.pointer(Some([0., 0.]), 0, false);
        p
    }
    #[test]
    fn inward_duo_and_trio_fit_the_200px_surface() {
        for count in 1..=3 {
            let mut p = visible(count);
            p.toggle(0, false);
            for e in p.entries(500) {
                assert!(e.operable);
                let r = e.hit_rect().unwrap();
                assert!(r[0] >= 0. && r[1] >= 0. && r[0] + r[2] <= 200. && r[1] + r[3] <= 200.);
                let expected = if count == 3 { 48. } else { 45. };
                assert!((distance(e.center, ORIGIN) - expected).abs() < 0.001);
            }
        }
    }
    #[test]
    fn hover_dwells_and_gap_grace_cancels_without_a_stale_close() {
        let mut p = visible(2);
        p.pointer(Some(ORIGIN), 10, false);
        p.tick(124, false);
        assert!(!p.is_open());
        p.tick(125, false);
        assert!(p.is_open());
        p.pointer(Some([120., 190.]), 400, false);
        assert!(p.is_open());
        p.pointer(Some([20., 20.]), 410, false);
        p.tick(554, false);
        assert!(p.is_open());
        p.pointer(Some(ORIGIN), 554, false);
        p.tick(600, false);
        assert!(p.is_open());
        p.pointer(None, 601, false);
        p.tick(746, false);
        assert!(!p.is_open());
    }
    #[test]
    fn reversal_preserves_the_presented_position() {
        let mut p = visible(3);
        p.toggle(0, false);
        let before = p.entries(60);
        p.close(60, false);
        let after = p.entries(60);
        assert_eq!(before[0].center, after[0].center);
        assert_eq!(before[1].alpha, after[1].alpha);
        p.toggle(100, false);
        assert!(p.entries(600).iter().all(|e| e.operable));
    }
    #[test]
    fn suppression_immediately_removes_motion_focus_and_hits() {
        let mut p = visible(3);
        p.toggle(0, false);
        p.focus(Some(Target::Action(1)), 50, false);
        p.set_available(false, 60, false);
        assert!(!p.visible());
        assert!(!p.is_open());
        assert!(p.entries(60).is_empty());
        assert_eq!(p.focused(), None);
        assert_eq!(p.hot(), None);
        assert_eq!(p.next_wake_ms(60), None);
        assert_eq!(p.pose(60), CatPose::default());
        p.set_available(true, 500, false);
        assert!(!p.is_open());
        assert!(p.entries(500).iter().all(|e| !e.operable));
    }
    #[test]
    fn keyboard_touch_escape_blur_and_action_closing_share_state() {
        let mut p = visible(2);
        p.focus(Some(Target::Trigger), 0, false);
        assert_eq!(p.navigate(1, 10, false), Some(Target::Action(0)));
        assert!(p.is_open());
        p.close(20, false);
        assert_eq!(p.focused(), Some(Target::Trigger));
        p.pointer(Some(ORIGIN), 21, false);
        p.tick(200, false);
        assert!(!p.is_open());
        p.toggle(201, true);
        assert!(p.entries(201).iter().all(|e| e.operable));
        assert!(p.activate(1, 202, true));
        assert!(!p.is_open());
        assert!(!p.activate(1, 203, true));
        p.toggle(210, true);
        p.blur(211);
        assert!(!p.is_open());
        assert_eq!(p.focused(), None);
    }
    #[test]
    fn zero_count_and_reduced_motion_are_inert_and_idle_is_sparse() {
        let mut zero = visible(0);
        zero.toggle(0, false);
        assert_eq!(zero.next_wake_ms(0), None);
        let mut p = visible(2);
        assert_eq!(p.next_wake_ms(0), Some(16));
        p.tick(438, false);
        assert_eq!(p.next_wake_ms(438), Some(822));
        p.tick(1260, false);
        assert_eq!(p.next_wake_ms(1260), Some(16));
        assert!(p.pose(1342).blink > 0.9);
        p.tick(1565, false);
        assert!(p.next_wake_ms(1565).unwrap() >= 3300);
        p.tick(1600, true);
        assert_eq!(p.pose(1600), CatPose::default());
        assert_eq!(p.next_wake_ms(1600), None);
        p.pointer(Some([160., 170.]), 1700, true);
        assert_eq!(p.pose(1700), CatPose::default());
    }
    #[test]
    fn hover_exit_before_dwell_never_opens_and_count_change_discards_focus() {
        let mut p = visible(3);
        p.pointer(Some(ORIGIN), 0, false);
        p.pointer(None, 114, false);
        p.tick(300, false);
        assert!(!p.is_open());
        p.focus(Some(Target::Action(2)), 400, true);
        p.set_count(2, 410, true);
        assert!(!p.is_open());
        assert_eq!(p.focused(), None);
        assert_eq!(p.entries(410).len(), 2);
    }
    #[test]
    fn interrupting_an_expression_keeps_the_sparse_idle_schedule() {
        let mut p = visible(2);
        p.tick(1260, false);
        p.pointer(Some(ORIGIN), 1300, false);
        p.pointer(None, 1301, false);
        p.tick(1800, false);
        assert!(p.next_wake_ms(1800).unwrap() > 1000);
    }
    #[test]
    fn a_touch_toggle_stays_open_until_pointer_exit_or_explicit_dismissal() {
        let mut p = visible(2);
        p.toggle(0, false);
        p.pointer(None, 500, false);
        p.tick(700, false);
        assert!(p.is_open());
        p.pointer(Some([20., 20.]), 701, false);
        p.tick(846, false);
        assert!(!p.is_open());
    }
    #[test]
    fn restoration_and_blur_require_leaving_the_trigger_before_hover_can_rearm() {
        let mut p = visible(2);
        p.toggle(0, true);
        p.set_available(false, 1, true);
        p.set_available(true, 2, true);
        p.pointer(Some(ORIGIN), 2, true);
        p.tick(200, true);
        assert!(!p.is_open());
        p.pointer(Some([130., 130.]), 201, true);
        p.pointer(Some(ORIGIN), 202, true);
        p.tick(317, true);
        assert!(p.is_open());
        p.blur(318);
        p.pointer(Some(ORIGIN), 319, true);
        p.tick(500, true);
        assert!(!p.is_open());
    }
    #[test]
    fn actual_trigger_focus_does_not_pin_a_mouse_opened_fan() {
        let mut p = visible(2);
        p.focus(Some(Target::Trigger), 0, false);
        p.toggle(0, false);
        p.pointer(Some([20., 20.]), 500, false);
        p.tick(645, false);
        assert!(!p.is_open());
        assert_eq!(p.focused(), Some(Target::Trigger));
    }
    #[test]
    fn keyboard_action_focus_accepts_immediate_activation_with_normal_motion() {
        for count in 1..=3 {
            for index in 0..count {
                for delay in [0, 1] {
                    let mut p = visible(count);
                    p.focus(Some(Target::Action(index)), 10, false);
                    assert!(
                        p.entries(10)
                            .iter()
                            .all(|entry| entry.operable && entry.alpha == 1.)
                    );
                    assert!(p.activate(index, 10 + delay, false));
                    assert!(!p.is_open());
                }
            }
        }
    }
    #[test]
    fn keyboard_endpoint_keeps_normal_cat_motion_and_touch_still_animates() {
        let mut p = visible(2);
        p.focus(Some(Target::Action(0)), 10, false);
        p.pointer(Some([160., 170.]), 11, false);
        assert!(p.pose(291).gaze[0] < 0.);
        assert!(p.pose(291).attention > 0.);
        let mut touch = visible(2);
        touch.toggle(10, false);
        assert!(
            touch
                .entries(10)
                .iter()
                .all(|entry| !entry.operable && entry.alpha == 0.)
        );
        assert!(touch.entries(500).iter().all(|entry| entry.operable));
    }
    #[test]
    fn crayon_settles_static_but_its_fan_still_responds() {
        for appearance in [
            CatAppearance::Milk,
            CatAppearance::Ginger,
            CatAppearance::Soot,
        ] {
            let mut p = visible(3);
            p.set_appearance(appearance, 0, false);
            assert_eq!(p.pose(0).entry_progress, 0.);
            p.tick(344, false);
            p.pointer(Some([170., 170.]), 500, false);
            assert_eq!(p.pose(600), CatPose::default());
            // Hover may arm the tool fan, but it never schedules a cat idle act.
            p.pointer(None, 601, false);
            p.tick(1000, false);
            assert_eq!(p.pose(1000), CatPose::default());
            assert_eq!(p.next_wake_ms(1000), None);
            p.toggle(1100, false);
            assert_eq!(p.next_wake_ms(1100), Some(16));
            p.tick(1600, false);
            assert!(p.entries(1600).iter().all(|e| e.operable));
            assert_eq!(p.pose(1600), CatPose::default());
        }
    }
    #[test]
    fn full_repeek_has_a_local_clock_and_reduced_or_hidden_stops_it() {
        let mut p = visible(2);
        assert_eq!(p.pose(0).entry_progress, 0.);
        assert!(p.pose(220).entry_progress > 0.4);
        p.set_visible(false, 230, false);
        assert_eq!(p.next_wake_ms(230), None);
        p.set_visible(true, 900, false);
        p.set_available(true, 900, false);
        assert_eq!(p.pose(900).entry_progress, 0.);
        p.tick(901, true);
        assert_eq!(p.pose(901), CatPose::default());
        assert_eq!(p.next_wake_ms(901), None);
    }
    #[test]
    fn visible_cat_does_not_reenter_when_drag_interaction_recovers() {
        for appearance in [
            CatAppearance::Classic,
            CatAppearance::AmeowBlue,
            CatAppearance::Apricot,
            CatAppearance::Milk,
            CatAppearance::Ginger,
            CatAppearance::Soot,
        ] {
            for drag_at in [100, 900] {
                let mut p = CornerPresentation::new(2);
                p.set_appearance(appearance, 0, false);
                p.set_visible(true, 0, false);
                p.set_available(true, 0, false);
                assert_eq!(p.pose(0).entry_progress, 0.);
                p.tick(drag_at, false);
                p.set_visible(true, drag_at, false);
                p.set_available(false, drag_at, false);
                assert_eq!(p.pose(drag_at), CatPose::default());
                assert_eq!(p.next_wake_ms(drag_at), None);
                p.set_visible(true, drag_at + 30, false);
                p.set_available(true, drag_at + 30, false);
                assert_eq!(p.pose(drag_at + 30), CatPose::default());
                assert_ne!(p.next_wake_ms(drag_at + 30), Some(16));
                p.set_visible(false, 2000, false);
                assert_eq!(p.next_wake_ms(2000), None);
                p.set_visible(true, 3000, false);
                p.set_available(true, 3000, false);
                assert_eq!(p.pose(3000).entry_progress, 0.);
                let duration = if p.crayon() { 344 } else { 438 };
                assert!((p.pose(3000 + duration / 2).entry_progress - 0.5).abs() < 0.001);
                p.tick(3000 + duration, false);
                assert_eq!(p.pose(3000 + duration), CatPose::default());
            }
        }
    }
    #[test]
    fn hidden_and_reduced_presentation_have_no_entry_timer() {
        for appearance in [CatAppearance::Classic, CatAppearance::Milk] {
            let mut p = CornerPresentation::new(2);
            p.set_appearance(appearance, 0, false);
            p.set_available(true, 0, false);
            assert!(!p.visible());
            assert_eq!(p.next_wake_ms(0), None);
            p.set_visible(true, 10, true);
            p.set_available(true, 10, true);
            assert_eq!(p.pose(10), CatPose::default());
            assert_eq!(p.next_wake_ms(10), None);
            p.set_visible(false, 20, true);
            assert_eq!(p.next_wake_ms(20), None);
            p.set_visible(true, 30, false);
            p.set_available(true, 30, false);
            assert_eq!(p.pose(30).entry_progress, 0.);
            assert_eq!(p.next_wake_ms(30), Some(16));
        }
    }
}
