//! Bounded CPU particle simulation and depth-tested billboard instances.
pub mod cue;
mod flame;
pub use flame::Flame;
use glam::{Vec3, Vec4};
use std::f32::consts::TAU;
/// Ordinary bursts ramp up during the first eighth of life, then fade
/// quadratically. Use Particles::steady for full opacity from frame zero.
#[derive(Clone, Copy, Debug)]
pub struct Effect {
    /// Emitter disk in the XZ plane, metres.
    pub spread: f32,
    pub velocity: Vec3,
    pub scatter: f32,
    pub acceleration: Vec3,
    pub life: f32,
    pub radius: [f32; 2],
    /// Linear color and opacity.
    pub color: Vec4,
}
#[derive(Clone, Copy, Debug)]
struct Particle {
    origin: Vec3,
    velocity: Vec3,
    age: f32,
    steady: bool,
    effect: Effect,
}
impl Particle {
    fn vertex(&self) -> [f32; 8] {
        let t = self.age / self.effect.life;
        let p = self.origin
            + self.velocity * self.age
            + self.effect.acceleration * (0.5 * self.age * self.age);
        let size = self.effect.radius[0] * (1. - t) + self.effect.radius[1] * t;
        let [r, g, b, a] = self.effect.color.to_array();
        [
            p.x,
            p.y,
            p.z,
            size,
            r,
            g,
            b,
            if self.steady {
                a
            } else {
                a * (t * 8.).min(1.) * (1. - t * t)
            },
        ]
    }
}
/// Fractional emission clock. Advance the pool once before ticking emitters.
/// Newly born particles are advanced by the remainder of their first frame.
#[derive(Default)]
pub struct Emitter {
    phase: f64,
}
impl Emitter {
    pub fn tick(
        &mut self,
        pool: &mut Particles,
        at: Vec3,
        effect: Effect,
        rate: f32,
        dt: f32,
    ) -> usize {
        if !dt.is_finite() || !rate.is_finite() || dt <= 0. || rate <= 0. {
            return 0;
        }
        let total = self.phase + rate as f64 * dt as f64;
        self.phase = total.fract();
        let n = (total
            .floor()
            .min((effect.life as f64 * rate as f64 - self.phase).ceil())) as usize;
        let start = pool.live.len();
        let accepted = pool.burst(at, effect, n);
        for (i, p) in pool.live[start..].iter_mut().rev().enumerate() {
            p.age = ((i as f64 + self.phase) / rate as f64) as f32;
        }
        accepted
    }
}

pub struct Particles {
    live: Vec<Particle>,
    limit: usize,
    depth_sort: bool,
    seed: u32,
    dropped: u64,
}
impl Particles {
    pub fn new(limit: usize, seed: u32) -> Self {
        Self {
            limit,
            depth_sort: true,
            seed,
            live: Vec::with_capacity(limit.min(4096)),
            dropped: 0,
        }
    }
    /// Sort back to front by centre depth in each view (default), or draw
    /// in birth order. Equal depths always retain birth order.
    pub fn set_depth_sort(&mut self, enabled: bool) {
        self.depth_sort = enabled;
    }
    pub fn limit(&self) -> usize {
        self.limit
    }
    pub fn alive(&self) -> usize {
        self.live.len()
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn clear(&mut self) {
        self.live.clear()
    }
    fn random(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }
    /// Return the number admitted. Invalid emitters and overflow never
    /// evict existing particles or allocate past the configured limit.
    pub fn burst(&mut self, origin: Vec3, effect: Effect, count: usize) -> usize {
        let valid = origin.is_finite()
            && effect.velocity.is_finite()
            && effect.acceleration.is_finite()
            && effect.color.is_finite()
            && effect.life > 0.
            && effect.life.is_finite()
            && [
                effect.spread,
                effect.scatter,
                effect.radius[0],
                effect.radius[1],
            ]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.);
        let n = if valid {
            count.min(self.limit - self.live.len())
        } else {
            0
        };
        self.dropped = self.dropped.saturating_add((count - n) as u64);
        for _ in 0..n {
            let (s, c) = (self.random() * TAU).sin_cos();
            let offset = Vec3::new(s, 0., c) * self.random().sqrt() * effect.spread;
            let noise = Vec3::new(self.random(), self.random(), self.random()) * 2. - Vec3::ONE;
            self.live.push(Particle {
                origin: origin + offset,
                velocity: effect.velocity + noise * effect.scatter,
                age: 0.,
                steady: false,
                effect,
            });
        }
        n
    }
    /// As burst, with constant authored opacity until expiration.
    pub fn steady(&mut self, origin: Vec3, effect: Effect, count: usize) -> usize {
        let start = self.live.len();
        let n = self.burst(origin, effect, count);
        for particle in &mut self.live[start..] {
            particle.steady = true;
        }
        n
    }
    pub fn advance(&mut self, dt: f32) {
        if dt <= 0. || !dt.is_finite() {
            return;
        }
        self.live.retain_mut(|p| {
            p.age += dt;
            p.age < p.effect.life
        })
    }
    pub(crate) fn instances(&self, eye: Vec3, forward: Vec3) -> Vec<[f32; 8]> {
        let depth = |v: &[f32; 8]| (Vec3::from_slice(v) - eye).dot(forward);
        let mut items: Vec<_> = self
            .live
            .iter()
            .map(Particle::vertex)
            .filter(|p| p[7] > 0. && p[3] > 0. && depth(p) > 0. && p.iter().all(|v| v.is_finite()))
            .collect();
        if self.depth_sort {
            items.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
        }
        items
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_and_birth_times_survive_frame_subdivision() {
        let fx = Effect {
            spread: 0.1,
            velocity: Vec3::Y,
            scatter: 0.3,
            acceleration: Vec3::ZERO,
            life: 1.,
            radius: [0.1, 0.],
            color: Vec4::ONE,
        };
        let simulate = |steps| {
            let mut pool = Particles::new(16, 42);
            let mut emitter = Emitter::default();
            for _ in 0..steps {
                let dt = 1. / steps as f32;
                pool.advance(dt);
                emitter.tick(&mut pool, Vec3::Z, fx, 8., dt);
            }
            assert_eq!(pool.alive(), 8);
            pool.instances(Vec3::ZERO, Vec3::Z)
        };
        assert_eq!(simulate(1), simulate(32));
    }
    #[test]
    fn seeded_bursts_are_bounded_sorted_and_frame_independent() {
        let effect = Effect {
            velocity: Vec3::Y,
            spread: 0.3,
            scatter: 0.25,
            acceleration: -Vec3::Y,
            life: 1.,
            radius: [0.2, 0.1],
            color: Vec4::ONE,
        };
        let mut glow = Particles::new(1, 7);
        assert_eq!(glow.steady(Vec3::Z * 3., effect, 1), 1);
        assert_eq!(glow.instances(Vec3::ZERO, Vec3::Z)[0][7], 1.);
        glow.advance(0.99);
        assert_eq!(glow.instances(Vec3::ZERO, Vec3::Z)[0][7], 1.);
        glow.advance(0.02);
        assert_eq!(glow.alive(), 0);
        let mut a = Particles::new(12, 7);
        let mut b = Particles::new(12, 7);
        for p in [&mut a, &mut b] {
            assert_eq!(p.burst(Vec3::Z * 3., effect, 20), 12);
            assert_eq!(p.dropped(), 8);
        }
        a.advance(0.5);
        b.advance(0.25);
        b.advance(0.25);
        let vertices = a.instances(Vec3::ZERO, Vec3::Z);
        assert_eq!(vertices, b.instances(Vec3::ZERO, Vec3::Z));
        assert_eq!(vertices.len(), 12);
        assert!(vertices.windows(2).all(|v| v[0][2] >= v[1][2]));
        assert!(a.instances(Vec3::ZERO, -Vec3::Z).is_empty());
        a.advance(0.5);
        assert_eq!(a.alive(), 0);
        assert_eq!(a.burst(Vec3::NAN, effect, 2), 0);
    }
}
