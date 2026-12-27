use std::time::Duration;

#[derive(Default)]
pub(super) struct CaptureClock {
    paused_at: Option<Duration>,
    paused_total: Duration,
    #[cfg(windows)]
    pauses: Vec<(Duration, Duration)>,
}

impl CaptureClock {
    pub fn elapsed(&self, wall: Duration) -> Duration {
        self.paused_at
            .unwrap_or(wall)
            .saturating_sub(self.paused_total)
    }

    #[cfg(windows)]
    pub fn audio_segments(
        &self,
        host_time: Option<(Duration, Duration)>,
        wall_now: Duration,
        frames: usize,
        sample_rate: u32,
    ) -> Vec<(Duration, std::ops::Range<usize>)> {
        let age = host_time.map_or_else(
            || audio_frame_time(frames, sample_rate),
            |(sample, now)| now.saturating_sub(sample),
        );
        let start_nanos = wall_now.as_nanos() as i128 - age.as_nanos() as i128;
        let index_at = |wall: Duration| {
            (((wall.as_nanos() as i128 - start_nanos).max(0) as u128) * u128::from(sample_rate))
                .div_ceil(1_000_000_000)
                .min(frames as u128) as usize
        };
        let at_frame = |index| {
            wall_now
                .saturating_add(audio_frame_time(index, sample_rate))
                .saturating_sub(age)
        };
        let mut segments = Vec::new();
        let mut cursor = index_at(Duration::ZERO);
        let mut removed = Duration::ZERO;
        for (paused, resumed) in self
            .pauses
            .iter()
            .copied()
            .chain(self.paused_at.map(|at| (at, Duration::MAX)))
        {
            let end = index_at(paused);
            if end > cursor {
                segments.push((at_frame(cursor).saturating_sub(removed), cursor..end));
            }
            cursor = cursor.max(index_at(resumed));
            removed = removed.saturating_add(resumed.saturating_sub(paused));
            if cursor == frames {
                return segments;
            }
        }
        if cursor < frames {
            segments.push((at_frame(cursor).saturating_sub(removed), cursor..frames));
        }
        segments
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
            #[cfg(windows)]
            self.pauses.push((at, wall.max(at)));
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

#[cfg(windows)]
fn audio_frame_time(frames: usize, sample_rate: u32) -> Duration {
    let rate = u64::from(sample_rate);
    let frames = frames as u64;
    Duration::new(
        frames / rate,
        ((frames % rate) * 1_000_000_000 / rate) as u32,
    )
}

#[cfg(all(test, windows))]
mod audio_tests {
    use super::*;

    fn segments(
        clock: &CaptureClock,
        start_ms: u64,
        frames: usize,
        sample_rate: u32,
    ) -> Vec<(Duration, std::ops::Range<usize>)> {
        let origin = Duration::from_secs(10);
        let now = Duration::from_secs(5);
        clock.audio_segments(
            Some((origin + Duration::from_millis(start_ms), origin + now)),
            now,
            frames,
            sample_rate,
        )
    }

    #[test]
    fn audio_packets_clip_both_pause_boundaries_and_late_delivery() {
        for rate in [44_100, 48_000] {
            let mut clock = CaptureClock::default();
            clock.pause(Duration::from_secs(1));
            assert_eq!(
                segments(&clock, 950, rate / 10, rate as u32),
                vec![(Duration::from_millis(950), 0..rate / 20)]
            );
            assert!(segments(&clock, 1200, rate / 100, rate as u32).is_empty());
            clock.resume(Duration::from_millis(1600));
            assert_eq!(
                segments(&clock, 950, rate * 7 / 10, rate as u32),
                vec![
                    (Duration::from_millis(950), 0..rate / 20),
                    (Duration::from_secs(1), rate * 65 / 100..rate * 7 / 10),
                ]
            );
            assert_eq!(
                segments(&clock, 1600, rate / 100, rate as u32),
                vec![(Duration::from_secs(1), 0..rate / 100)]
            );
            assert!(segments(&clock, 1000, rate * 6 / 10, rate as u32).is_empty());
        }
    }

    #[test]
    fn audio_packets_trim_preroll_and_fallback_uses_the_same_pause_clock() {
        for rate in [44_100, 48_000] {
            let mut clock = CaptureClock::default();
            assert_eq!(
                clock.audio_segments(
                    Some((Duration::from_millis(9990), Duration::from_millis(10010))),
                    Duration::from_millis(10),
                    rate / 50,
                    rate as u32,
                ),
                vec![(Duration::ZERO, rate / 100..rate / 50)]
            );
            clock.pause(Duration::from_secs(1));
            clock.resume(Duration::from_millis(1600));
            assert_eq!(
                clock.audio_segments(None, Duration::from_secs(2), rate / 100, rate as u32),
                vec![(Duration::from_millis(1390), 0..rate / 100)]
            );
            assert!(
                clock
                    .audio_segments(None, Duration::ZERO, 0, rate as u32)
                    .is_empty()
            );
        }
    }

    #[test]
    fn audio_pause_boundaries_use_sample_starts_in_half_open_intervals() {
        let mut clock = CaptureClock::default();
        clock.pause(Duration::from_nanos(10_001));
        clock.resume(Duration::from_nanos(30_001));
        assert_eq!(
            clock.audio_segments(
                Some((Duration::ZERO, Duration::from_secs(1))),
                Duration::from_secs(1),
                5,
                44_100,
            ),
            vec![(Duration::ZERO, 0..1), (Duration::from_nanos(25_351), 2..5)]
        );
    }
}
