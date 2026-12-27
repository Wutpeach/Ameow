//! Visible-time performances from the approved Compact 02 rig.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub blink: f32,
    pub gaze: [f32; 2],
    pub head: [f32; 2],
    pub head_tilt: f32,
    pub ears: [f32; 2],
    pub grip: [f32; 2],
    pub load: [f32; 2],
    pub sleepy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Drowsy,
    Knead,
    Hide,
    SlowBlink,
    Pass,
    Welcome,
    Blink,
    Observe,
    Ears,
}
impl Action {
    pub fn duration(self) -> u64 {
        match self {
            Self::Drowsy => 4700,
            Self::Knead => 3200,
            Self::Hide => 3600,
            Self::SlowBlink => 2350,
            Self::Pass => 1850,
            Self::Welcome => 1750,
            Self::Blink => 360,
            Self::Observe => 3000,
            Self::Ears => 560,
        }
    }
}

/// A pure keyframe sampler, also used by native capture fixtures.
pub fn action_pose(action: Action, elapsed: u64, direction: f32) -> Pose {
    if elapsed >= action.duration() {
        return Pose::default();
    }
    let t = elapsed as f32;
    let d = direction.signum();
    let b = |a, u, v, z| pulse(t, a, u, v, z);
    let mut p = Pose::default();
    let mut tilt = 0.;
    match action {
        Action::Drowsy => {
            let ease = b(0., 1100., 2920., 3450.);
            let nod = b(370., 1320., 1480., 1910.);
            let slump = b(1680., 2710., 3040., 3420.);
            let startle = b(2970., 3340., 3410., 3950.);
            p.blink =
                (0.57 * ease + 0.43 * nod + 0.45 * slump + 0.72 * b(3750., 3870., 3900., 4080.)
                    - 0.7 * startle)
                    .clamp(0., 1.);
            p.head = [
                0.55 * d * slump,
                0.92 * ease + 1.23 * nod + 1.84 * slump - 1.7 * startle,
            ];
            tilt = d * (3. * ease + 4. * slump - 2.5 * startle);
            p.gaze[1] = 0.3 * ease - 0.45 * startle;
            p.ears = [
                (-7. * ease + 15. * b(2820., 2950., 3000., 3220.)).to_radians(),
                (7. * ease - 9. * b(3000., 3200., 3230., 3600.)).to_radians(),
            ];
            p.sleepy = true;
        }
        Action::Knead => {
            for i in 0..4 {
                let n = i % 2;
                let u = t - 420. * i as f32;
                let raise = pulse(u, 80., 335., 370., 566.);
                let press = pulse(u, 385., 585., 658., 923.);
                let sign = if n == 0 { -1. } else { 1. };
                p.grip[n] += raise;
                p.load[n] += press;
                p.head[0] += sign * (0.75 * press - 0.38 * raise);
                p.head[1] += 0.79 * press - 0.24 * raise;
                tilt += sign * (2.6 * press - 1.7 * raise);
            }
            p.blink = 0.86 * b(240., 740., 1990., 2590.) + 0.14 * b(960., 1240., 1500., 1850.);
            p.ears[0] = (-3. * b(300., 850., 1750., 2280.)).to_radians();
            p.ears[1] = -p.ears[0];
            p.sleepy = true;
        }
        Action::Hide => {
            let hide = b(290., 862., 1340., 1960.);
            let peek = b(1330., 1750., 2330., 2840.);
            let up = b(2380., 2670., 2700., 3120.);
            p.head = [
                d * 3.7 * b(880., 1520., 2230., 2920.),
                16.3 * hide + 1.8 * peek - 1.45 * up,
            ];
            p.blink = b(328., 560., 1130., 1440.) + b(2790., 2920., 2980., 3150.);
            tilt = d * (8. * peek - 1.6 * up);
            p.gaze = [-0.6 * d * peek, -0.3 * peek];
            p.ears = [
                (9. * b(930., 1050., 1100., 1370.)).to_radians(),
                (-6. * b(1090., 1250., 1300., 1540.)).to_radians(),
            ];
            p.sleepy = true;
        }
        Action::SlowBlink => {
            let hold = b(240., 960., 1480., 2100.);
            p.blink = hold;
            p.head[1] = 0.89 * b(355., 1150., 1340., 2230.);
            tilt = -d * 3.6 * b(130., 800., 1400., 2180.);
            p.ears = [(-6. * hold).to_radians(), (6. * hold).to_radians()];
            p.gaze[1] = -0.2 * b(0., 240., 360., 550.);
            p.sleepy = true;
        }
        Action::Pass => {
            let lift = b(0., 112., 162., 410.) + 0.42 * b(260., 355., 396., 610.);
            let watch = b(185., 550., 920., 1630.);
            p.ears = [
                if d < 0. { 15. * lift } else { 3. * watch },
                if d > 0. { -15. * lift } else { -3. * watch },
            ]
            .map(f32::to_radians);
            p.gaze = [d * 0.88 * b(93., 260., 960., 1380.), -0.22 * watch];
            tilt = d * 7. * watch;
            p.head = [d * 0.66 * watch, -0.71 * watch];
        }
        Action::Welcome => {
            let h = b(96., 408., 795., 1450.);
            p.gaze = [
                0.64 * d * b(0., 184., 820., 1300.),
                -0.46 * b(0., 184., 900., 1330.),
            ];
            p.head = [
                0.76 * d * h,
                -2.65 * h + 0.41 * b(1120., 1420., 1440., 1660.),
            ];
            tilt = d * 3.5 * h;
            p.ears = [(5. * h).to_radians(), (-5. * h).to_radians()];
            p.load = [0.8 * h; 2];
            p.blink = 0.7 * b(1040., 1160., 1208., 1380.);
        }
        Action::Blink => p.blink = b(0., 115., 155., 360.),
        Action::Observe => {
            let eye = b(0., 320., 1950., 2500.);
            let head = b(650., 1150., 2200., 3000.);
            p.gaze = [d * 0.6 * eye, -0.12 * eye];
            p.head = [d * 0.3 * head, -0.06 * head];
            tilt = d * 4.297 * head;
        }
        Action::Ears => {
            let first = b(0., 120., 170., 390.);
            let second = b(110., 230., 280., 560.);
            p.ears = if d > 0. {
                [8.02 * first, -2.58 * second]
            } else {
                [2.58 * second, -8.02 * first]
            };
            p.ears = p.ears.map(f32::to_radians);
        }
    }
    p.head_tilt = tilt.to_radians();
    p
}

#[derive(Clone, Copy)]
struct Act {
    action: Action,
    at: u64,
    direction: f32,
}
#[derive(Default)]
struct Pointer {
    target: [f32; 2],
    eye: [f32; 2],
    head: [f32; 2],
    previous: Option<([f32; 2], u64)>,
    near: bool,
}
impl Pointer {
    fn moving(&self) -> bool {
        (0..2).any(|i| {
            (self.target[i] - self.eye[i]).abs() + (self.target[i] - self.head[i]).abs() > 0.003
        })
    }
    fn sample(&mut self, dt: u64) -> Pose {
        for i in 0..2 {
            self.eye[i] += (self.target[i] - self.eye[i]) * (1. - (-(dt as f32) / 62.).exp());
            self.head[i] += (self.eye[i] - self.head[i]) * (1. - (-(dt as f32) / 205.).exp());
        }
        Pose {
            gaze: [self.eye[0] * 0.94, self.eye[1] * 0.53],
            head: [self.head[0] * 1.25, self.head[1] * 1.34],
            head_tilt: (self.head[0] * 7.).to_radians(),
            ears: [
                (5. * (-self.head[0]).max(0.)).to_radians(),
                (-5. * self.head[0].max(0.)).to_radians(),
            ],
            ..Pose::default()
        }
    }
}

pub struct Idle {
    rng: u64,
    visible_time: u64,
    last_wall_time: Option<u64>,
    last_pose: Pose,
    due: u64,
    sequence: usize,
    act: Option<Act>,
    pointer: Pointer,
    cooldown: u64,
    was_reduced: bool,
}
impl Idle {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: seed,
            visible_time: 0,
            last_wall_time: None,
            last_pose: Pose::default(),
            due: 1300,
            sequence: 0,
            act: None,
            pointer: Pointer::default(),
            cooldown: 0,
            was_reduced: false,
        }
    }
    fn random(&mut self, min: u64, max: u64) -> u64 {
        self.rng = self.rng.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        min + (z ^ (z >> 31)) % (max - min + 1)
    }
    /// Existing window-relative pointer sample, in the 60px Compact artwork coordinates.
    pub fn pointer(&mut self, local: Option<[f32; 2]>, now: u64) {
        if self.was_reduced || self.last_wall_time.is_none() {
            return;
        }
        let local = local.filter(|v| v.iter().all(|n| n.is_finite()));
        let near = local.is_some_and(|v| (v[0] - 30.).hypot(v[1] - 30.) < 115.);
        let fresh = near && !self.pointer.near;
        self.pointer.near = near;
        if let Some(v) = local {
            let dx = v[0] - 30.;
            let dy = v[1] - 30.;
            let distance = dx.hypot(dy).max(21.);
            let speed = self.pointer.previous.map_or(0., |(last, at)| {
                (v[0] - last[0]).hypot(v[1] - last[1]) / now.saturating_sub(at).max(1) as f32
            });
            self.pointer.previous = Some((v, now));
            self.pointer.target = if near {
                [dx / distance, dy / distance]
            } else {
                [0.; 2]
            };
            if fresh && self.visible_time >= self.cooldown {
                let action = if speed > 1.2 {
                    Some(Action::Pass)
                } else if dy < 0. && speed < 0.6 {
                    Some(Action::Welcome)
                } else {
                    None
                };
                self.act = action.map(|action| Act {
                    action,
                    at: self.visible_time,
                    direction: if dx < 0. { -1. } else { 1. },
                });
                self.cooldown = self.visible_time + if speed > 1.2 { 3500 } else { 2100 };
            }
        } else {
            self.pointer.target = [0.; 2];
            self.pointer.previous = None;
        }
    }
    pub fn sample(&mut self, now: u64, visible: bool, reduced: bool) -> (Pose, Option<u64>) {
        if reduced {
            self.was_reduced = true;
            self.last_wall_time = None;
            self.act = None;
            self.pointer = Pointer::default();
            self.last_pose = Pose::default();
            self.due = self.visible_time + 1300;
            return (self.last_pose, None);
        }
        self.was_reduced = false;
        if !visible {
            self.last_wall_time = None;
            self.pointer = Pointer::default();
            return (self.last_pose, None);
        }
        let dt = self
            .last_wall_time
            .map_or(0, |last| now.saturating_sub(last));
        self.visible_time = self.visible_time.saturating_add(dt);
        self.last_wall_time = Some(now);
        if self
            .act
            .is_some_and(|a| self.visible_time.saturating_sub(a.at) >= a.action.duration())
        {
            self.act = None;
            self.due = self.visible_time + self.random(4200, 7300);
        }
        if self.act.is_none()
            && !self.pointer.near
            && !self.pointer.moving()
            && self.visible_time >= self.due
        {
            const ORDER: [Action; 17] = [
                Action::Blink,
                Action::Ears,
                Action::Observe,
                Action::Blink,
                Action::SlowBlink,
                Action::Blink,
                Action::Knead,
                Action::Ears,
                Action::Blink,
                Action::Observe,
                Action::Blink,
                Action::Drowsy,
                Action::Blink,
                Action::Ears,
                Action::Observe,
                Action::Blink,
                Action::Hide,
            ];
            let action = ORDER[self.sequence % ORDER.len()];
            self.sequence = self.sequence.wrapping_add(1);
            let direction = if self.random(0, 1) == 0 { -1. } else { 1. };
            self.act = Some(Act {
                action,
                at: self.visible_time,
                direction,
            });
        }
        let tracking = self.pointer.near || self.pointer.moving();
        let pose = if let Some(a) = self.act {
            action_pose(
                a.action,
                self.visible_time.saturating_sub(a.at),
                a.direction,
            )
        } else if tracking {
            self.pointer.sample(dt.min(65))
        } else {
            Pose::default()
        };
        self.last_pose = pose;
        let delay = if self.act.is_some() || self.pointer.moving() {
            Some(16)
        } else if self.pointer.near {
            None
        } else {
            Some(self.due.saturating_sub(self.visible_time).max(1))
        };
        (pose, delay)
    }
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn pulse(t: f32, start: f32, up: f32, down: f32, end: f32) -> f32 {
    smooth((t - start) / (up - start)) * (1. - smooth((t - down) / (end - down)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_performances_settle_and_stay_finite() {
        for action in [
            Action::Drowsy,
            Action::Knead,
            Action::Hide,
            Action::SlowBlink,
            Action::Pass,
            Action::Welcome,
            Action::Blink,
            Action::Observe,
            Action::Ears,
        ] {
            for direction in [-1., 1.] {
                for t in (0..action.duration()).step_by(10) {
                    let p = action_pose(action, t, direction);
                    assert!((0. ..=1.).contains(&p.blink));
                    assert!(
                        p.head
                            .into_iter()
                            .chain(p.gaze)
                            .chain(p.ears)
                            .chain(p.grip)
                            .chain(p.load)
                            .all(f32::is_finite)
                    );
                }
                assert_eq!(
                    action_pose(action, action.duration(), direction),
                    Pose::default()
                );
            }
        }
    }
    #[test]
    fn kneading_alternates_and_blink_closes_without_moving_paws() {
        let left = action_pose(Action::Knead, 600, 1.);
        let right = action_pose(Action::Knead, 1020, 1.);
        assert!(left.load[0] > left.load[1]);
        assert!(right.load[1] > right.load[0]);
        let blink = action_pose(Action::Blink, 130, 1.);
        assert_eq!(blink.blink, 1.);
        assert_eq!(blink.grip, [0.; 2]);
        assert!(action_pose(Action::Hide, 1000, 1.).head[1] > 16.);
    }
    #[test]
    fn observe_eyes_lead_head() {
        let early = action_pose(Action::Observe, 200, 1.);
        assert!(early.gaze[0] > 0.);
        assert_eq!(early.head, [0.; 2]);
        assert!(action_pose(Action::Observe, 1000, 1.).head[0] > 0.);
    }
    #[test]
    fn hidden_and_reduced_stop_wakes_and_hidden_time_does_not_advance() {
        let mut idle = Idle::new(3);
        idle.sample(0, true, false);
        idle.sample(1300, true, false);
        let before = idle.sample(1360, true, false).0;
        assert!(before.blink > 0.);
        assert_eq!(idle.sample(1400, false, false), (before, None));
        assert_eq!(idle.sample(90000, true, false).0, before);
        assert_eq!(idle.sample(90001, true, true), (Pose::default(), None));
        assert_eq!(
            idle.sample(100000, true, false),
            (Pose::default(), Some(1300))
        );
    }
    #[test]
    fn local_pointer_tracks_settles_and_releases_without_polling() {
        let mut idle = Idle::new(0);
        idle.sample(0, true, false);
        idle.pointer(Some([55., 40.]), 10);
        for t in (16..4000).step_by(16) {
            idle.sample(t, true, false);
        }
        let (p, delay) = idle.sample(4000, true, false);
        assert!(p.gaze[0] > 0.8);
        assert_eq!(delay, None);
        idle.pointer(None, 4001);
        for t in (4016..7000).step_by(16) {
            idle.sample(t, true, false);
        }
        let (p, delay) = idle.sample(7000, true, false);
        assert!(p.gaze[0].abs() < 0.01);
        assert!(delay.unwrap() > 16);
        idle.sample(7001, true, true);
        idle.pointer(Some([20., 10.]), 7002);
        assert_eq!(idle.sample(7003, true, true), (Pose::default(), None));
    }
    #[test]
    fn quick_pass_and_slow_approach_choose_distinct_reactions() {
        let mut idle = Idle::new(0);
        idle.sample(0, true, false);
        idle.pointer(Some([200., 30.]), 1);
        idle.pointer(Some([50., 20.]), 10);
        assert!(matches!(
            idle.act,
            Some(Act {
                action: Action::Pass,
                ..
            })
        ));
        let mut idle = Idle::new(0);
        idle.sample(0, true, false);
        idle.pointer(Some([20., 10.]), 10);
        assert!(matches!(
            idle.act,
            Some(Act {
                action: Action::Welcome,
                ..
            })
        ));
    }
}
