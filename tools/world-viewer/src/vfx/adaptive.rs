//! Optional live quality control. Never feed wall time into replay or game state.
use super::score::Quality;
use std::time::Duration;

/// A slow streak reduces detail. Recover one tier only after sustained headroom.
pub struct Adaptive {
    target: Duration,
    tier: Quality,
    slow: u8,
    fast: u8,
}

impl Adaptive {
    pub fn new(target: Duration) -> Self {
        Self {
            target,
            tier: Quality::High,
            slow: 0,
            fast: 0,
        }
    }
    pub fn tier(&self) -> Quality {
        self.tier
    }

    /// Feed one completed frame interval per presentation. Zero disables the controller.
    /// Returns the new tier on change. Apply the result with Vfx::quality.
    pub fn observe(&mut self, elapsed: Duration) -> Option<Quality> {
        if self.target.is_zero() || elapsed.is_zero() {
            return None;
        }
        let ratio = elapsed.as_secs_f64() / self.target.as_secs_f64();
        self.slow = if ratio > 1.08 { self.slow + 1 } else { 0 };
        self.fast = if ratio < 0.78 { self.fast + 1 } else { 0 };
        let next = if self.slow >= 6 {
            self.slow = 0;
            match self.tier {
                Quality::High => Quality::Medium,
                _ => Quality::Low,
            }
        } else if self.fast >= 72 {
            self.fast = 0;
            match self.tier {
                Quality::Low => Quality::Medium,
                _ => Quality::High,
            }
        } else {
            return None;
        };
        if self.tier == next {
            return None;
        }
        self.tier = next;
        Some(next)
    }
}

#[test]
fn ignore_hitches_and_recover_gradually() {
    let mut a = Adaptive::new(Duration::from_millis(32));
    for _ in 0..100 {
        assert_eq!(a.observe(Duration::from_millis(90)), None);
        assert_eq!(a.observe(Duration::from_millis(32)), None);
    }
    for tier in [Quality::Medium, Quality::Low] {
        for _ in 0..5 {
            assert_eq!(a.observe(Duration::from_millis(39)), None);
        }
        assert_eq!(a.observe(Duration::from_millis(39)), Some(tier));
    }
    for tier in [Quality::Medium, Quality::High] {
        for _ in 0..71 {
            assert_eq!(a.observe(Duration::from_millis(21)), None);
        }
        assert_eq!(a.observe(Duration::from_millis(21)), Some(tier));
    }
}
