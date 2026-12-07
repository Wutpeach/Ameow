use std::time::Duration;

#[derive(Default)]
pub(super) struct CaptureClock {
    paused_at: Option<Duration>,
    paused_total: Duration,
}

impl CaptureClock {
    pub fn elapsed(&self, wall: Duration) -> Duration {
        self.paused_at
            .unwrap_or(wall)
            .saturating_sub(self.paused_total)
    }

    pub fn paused(&self) -> bool {
        self.paused_at.is_some()
    }

    pub fn pause(&mut self, wall: Duration) {
        self.paused_at.get_or_insert(wall);
    }

    pub fn resume(&mut self, wall: Duration) {
        if let Some(at) = self.paused_at.take() {
            self.paused_total += wall.saturating_sub(at);
        }
    }
}

#[cfg(test)]
#[test]
fn pause_is_idempotent_and_removes_paused_time() {
    let mut clock = CaptureClock::default();
    let sec = Duration::from_secs;
    clock.pause(sec(2));
    clock.pause(sec(4));
    assert_eq!(clock.elapsed(sec(8)), sec(2));
    clock.resume(sec(8));
    clock.resume(sec(9));
    assert_eq!(clock.elapsed(sec(9)), sec(3));
    clock.pause(sec(10));
    clock.resume(sec(12));
    assert_eq!(clock.elapsed(sec(13)), sec(5));
}
