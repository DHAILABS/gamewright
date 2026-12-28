//! Local wildlife simulation. Dormant animals keep their identity and resume on approach.
use glam::Vec2;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grazer {
    pub home: Vec2,
    pub pos: Vec2,
    pub velocity: Vec2,
    pub alarm: u16,
}
impl Grazer {
    pub fn new(home: Vec2) -> Self {
        Self {
            home,
            pos: home,
            velocity: Vec2::ZERO,
            alarm: 0,
        }
    }
    pub fn valid(&self) -> bool {
        self.home.is_finite()
            && self.pos.is_finite()
            && self.velocity.is_finite()
            && self.home.abs().max_element() <= 500.
            && self.pos.abs().max_element() < 600.
            && self.velocity.length() <= 8.
    }
    /// Ten updates per second. The caller supplies a fixed-step clock and a terrain predicate.
    pub fn step(
        &mut self,
        tick: u32,
        id: usize,
        observer: Vec2,
        hazards: &[Vec2],
        allows: impl Fn(Vec2) -> bool,
    ) {
        if self.pos.distance_squared(observer) > 100. * 100. {
            return;
        }
        let nearest = hazards
            .iter()
            .copied()
            .chain([observer])
            .min_by(|a, b| {
                a.distance_squared(self.pos)
                    .total_cmp(&b.distance_squared(self.pos))
            })
            .unwrap();
        if self.pos.distance_squared(nearest) < 10. * 10. {
            self.alarm = 40;
        }
        let target = if self.pos.distance(self.home) > 33. {
            (self.home - self.pos).normalize_or_zero() * 2.
        } else if self.alarm > 0 {
            (self.pos - nearest).try_normalize().unwrap_or(Vec2::X) * 6.3
        } else {
            let phase = (tick / 100) as f32 * 1.53 + id as f32 * 2.6;
            (self.home + Vec2::from_angle(phase) * 7. - self.pos).clamp_length_max(1.4)
        };
        self.alarm = self.alarm.saturating_sub(1);
        self.velocity = self.velocity.lerp(target, 0.24);
        let next = self.pos + self.velocity * 0.1;
        if allows(next) {
            self.pos = next;
        } else {
            self.velocity = Vec2::ZERO;
        }
    }
}
#[test]
fn dormant_flee_and_avoid_river() {
    let mut a = Grazer::new(Vec2::X);
    a.step(0, 0, Vec2::splat(255.), &[], |_| true);
    assert_eq!(a.pos, a.home);
    for i in 0..20 {
        a.step(i, 0, Vec2::ZERO, &[], |p| p.x < 6.);
    }
    assert!(a.pos.x > 4. && a.pos.x < 6. && a.alarm > 0 && a.valid())
}
