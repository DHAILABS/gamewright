//! Convert elapsed rendering time into fixed simulation steps. Accumulate a
//! rational number of ticks so the clock never rounds a period to whole ns.
use std::time::Duration;

const SECOND: u128 = 1_000_000_000;
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub steps: u32,
    /// Time discarded at the catch-up limit. Never advance a simulation's
    /// tick number for these intervals.
    pub discarded_intervals: u128,
    pub step_seconds: f32,
    pub alpha: f32,
    pub until_next: Duration,
}
#[derive(Clone, Debug)]
pub struct Fixed {
    hz: u32,
    limit: u32,
    units: u128,
}
impl Fixed {
    pub fn new(hz: u32, limit: u32) -> Result<Self, &'static str> {
        if hz == 0 || hz > 1_000_000_000 || limit == 0 {
            return Err("invalid fixed rate or step limit");
        }
        Ok(Self {
            hz,
            limit,
            units: 0,
        })
    }
    /// Schedule the first tick immediately, including if no wall time has passed.
    pub fn primed(mut self) -> Self {
        self.units = SECOND;
        self
    }
    /// Discard any partial tick when resetting the owner or beginning a new session.
    pub fn reset(&mut self) {
        self.units = 0
    }
    pub fn advance(&mut self, elapsed: Duration) -> Frame {
        let hz = u128::from(self.hz);
        self.units += elapsed.as_nanos() * hz;
        let due = self.units / SECOND;
        self.units %= SECOND;
        let steps = due.min(u128::from(self.limit)) as u32;
        Frame {
            steps,
            discarded_intervals: due - u128::from(steps),
            step_seconds: 1. / self.hz as f32,
            alpha: ((self.units as f64 / SECOND as f64) as f32).min(1. - f32::EPSILON),
            until_next: Duration::from_nanos((SECOND - self.units).div_ceil(hz) as u64),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_ticks_for_mixed_presentation_rates() {
        for hz in [24, 50, 60, 120] {
            for fps in [25, 30, 59, 60, 75, 144, 240] {
                let mut clock = Fixed::new(hz, 8).unwrap();
                let mut last = Duration::ZERO;
                let mut ticks = 0;
                for i in 1..=fps * 60 {
                    let now = Duration::from_nanos(i * 1_000_000_000 / fps);
                    let f = clock.advance(now - last);
                    assert_eq!(f.discarded_intervals, 0);
                    assert!(f.until_next > Duration::ZERO && (0.0..1.0).contains(&f.alpha));
                    ticks += f.steps;
                    assert_eq!(u128::from(ticks), now.as_nanos() * u128::from(hz) / SECOND);
                    last = now;
                }
                assert_eq!(ticks, hz * 60);
            }
        }
    }
    #[test]
    fn catchup_preserves_partial_time_without_inventing_ticks() {
        let mut clock = Fixed::new(60, 5).unwrap().primed();
        assert_eq!(clock.advance(Duration::ZERO).steps, 1);
        let frame = clock.advance(Duration::from_millis(1025));
        assert_eq!((frame.steps, frame.discarded_intervals), (5, 56));
        assert_eq!(frame.alpha, 0.5);
        assert_eq!(frame.until_next, Duration::from_nanos(8_333_334));
        assert_eq!(
            clock
                .advance(frame.until_next - Duration::from_nanos(1))
                .steps,
            0
        );
        assert_eq!(clock.advance(Duration::from_nanos(1)).steps, 1);
        assert!(clock.advance(Duration::MAX).discarded_intervals > 0);
        clock.reset();
        assert_eq!(clock.advance(Duration::ZERO).alpha, 0.);
        assert!(Fixed::new(0, 1).is_err() && Fixed::new(10, 0).is_err());
    }
}
