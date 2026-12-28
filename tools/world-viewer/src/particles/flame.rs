//! A fire that keeps burning at one point, and the light it gives.
use super::{Effect, Emitter, Particles};
use crate::lights::Light;
use glam::{Vec3, Vec4};

/// A lantern, a torch, a hearth or a beacon. Keep one per fire, call
/// `Particles::advance` once a frame and then `tick` on each flame, and add
/// `light` to the scene's lights if the fire should light its surroundings.
///
/// ```
/// use glam::Vec3;
/// use world_viewer::particles::{Flame, Particles};
/// let mut pool = Particles::new(256, 1);
/// let mut lantern = Flame::new(Vec3::new(2., 3.4, 0.), 0.12);
/// for _ in 0..120 {
///     pool.advance(1. / 60.);
///     lantern.tick(&mut pool, 1. / 60.);
/// }
/// assert!(pool.alive() > 0 && pool.alive() <= Flame::MOST);
/// let glow = lantern.light(8., Vec3::new(12., 7.5, 3.5));
/// assert_eq!(glow.position, Vec3::new(2., 3.46, 0.));
/// ```
pub struct Flame {
    /// The foot of the flame. Move it and the fire follows.
    pub at: Vec3,
    /// Height of the flame in metres: about 0.12 in a lantern, 0.4 on a torch,
    /// 0.9 in a hearth and 2 or more on a beacon.
    pub height: f32,
    /// Linear colour of the body: the tongues that rise and thin out.
    pub color: Vec3,
    /// Linear colour of the heart, the bright core low in the flame. `None`
    /// is the body's colour times (1.6, 3.5, 5.5): a yellow brighter than
    /// white, which blooms when the post chain is on and which a filmic tone
    /// curve turns towards white. A fire that should stay orange under such a
    /// curve wants a heart with little green and less blue, as
    /// `Flame::embers` sets.
    pub heart: Option<Vec3>,
    /// The heart's width against the usual, which is 0.46 of the flame's
    /// height where it starts: 1 as always, 0.5 half as wide, 0 no heart.
    pub heart_size: f32,
    /// How far the light's strength swings around its mean, as a share: 0.15
    /// to start with, 0 for a steady light.
    pub flicker: f32,
    /// The speed of what carries the flame, in metres a second, so that a carried flame
    /// moves along with its bearer instead of trailing behind. Zero for a standing fire.
    pub drift: Vec3,
    /// Where it was lit. Sets its flicker apart from its neighbours' and stays as it moves.
    lit_at: Vec3,
    core: Emitter,
    tongues: Emitter,
    seconds: f64,
}
impl Flame {
    /// The most particles one flame has alive at once.
    pub const MOST: usize = 16;
    pub fn new(at: Vec3, height: f32) -> Self {
        Self {
            at,
            height,
            color: Vec3::new(1.9, 0.62, 0.13),
            heart: None,
            heart_size: 1.,
            flicker: 0.15,
            drift: Vec3::ZERO,
            lit_at: at,
            core: Emitter::default(),
            tongues: Emitter::default(),
            seconds: 0.,
        }
    }
    /// A deep orange-red fire that keeps its colour under a filmic tone curve
    /// with bloom and raised saturation: a red body, and a smaller orange
    /// heart in place of the yellow-white one.
    pub fn embers(mut self) -> Self {
        self.color = Vec3::new(1.5, 0.26, 0.03);
        self.heart = Some(Vec3::new(2.2, 0.48, 0.05));
        self.heart_size = 0.7;
        self
    }
    /// Give birth to this frame's share of the flame. Returns how many
    /// particles the pool took. A full pool or an unusable flame takes none.
    pub fn tick(&mut self, pool: &mut Particles, dt: f32) -> usize {
        if !(dt.is_finite() && dt > 0. && self.height.is_finite() && self.height > 0.) {
            return 0;
        }
        self.seconds += dt as f64;
        let h = self.height;
        let wide = if self.heart_size.is_finite() { self.heart_size.clamp(0., 4.) } else { 1. };
        let bright = match self.heart {
            Some(color) if color.is_finite() && color.min_element() >= 0. => color,
            _ => self.color * Vec3::new(1.6, 3.5, 5.5),
        };
        let heart = Effect {
            spread: h * 0.05,
            velocity: Vec3::Y * h * 0.75 + self.drift,
            scatter: h * 0.06,
            acceleration: Vec3::ZERO,
            life: 0.36,
            radius: [h * 0.46 * wide, h * 0.2 * wide],
            color: bright.extend(1.),
        };
        let tongue = Effect {
            spread: h * 0.08,
            velocity: Vec3::Y * h * 1.1 + self.drift,
            scatter: h * 0.16,
            acceleration: Vec3::Y * h * 0.6,
            life: 0.58,
            radius: [h * 0.4, h * 0.05],
            color: Vec4::from((self.color, 0.85)),
        };
        let hearts = if wide > 0. {
            self.core.tick(pool, self.at + Vec3::Y * h * 0.12, heart, 12., dt)
        } else {
            0
        };
        hearts
            + self.tongues.tick(pool, self.at + Vec3::Y * h * 0.1, tongue, 16., dt)
    }
    /// A point light at the flame that flickers with it. `color` is the mean
    /// radiance one metre away, as in `Light::point`. Two flames in different
    /// places flicker out of step, and the same flame after the same ticks
    /// always gives the same light.
    pub fn light(&self, range: f32, color: Vec3) -> Light {
        let t = self.seconds as f32;
        let p = self.lit_at.dot(Vec3::new(12.9898, 78.233, 37.719)).sin() * 43.75;
        let swing =
            0.5 * (t * 9.3 + p).sin() + 0.3 * (t * 21.1 + p * 1.7).sin() + 0.2 * (t * 37.9 + p * 2.3).sin();
        let flicker = if self.flicker.is_finite() { self.flicker.clamp(0., 1.) } else { 0. };
        Light::point(self.at + Vec3::Y * self.height * 0.5, range, color * (1. + flicker * swing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn burn(flame: &mut Flame, pool: &mut Particles, seconds: f32, hz: u32) {
        for _ in 0..(seconds * hz as f32) as u32 {
            pool.advance(1. / hz as f32);
            flame.tick(pool, 1. / hz as f32);
        }
    }
    #[test]
    fn a_flame_burns_steadily_within_its_budget_and_height() {
        let at = Vec3::new(3., 2., -1.);
        let mut pool = Particles::new(64, 9);
        let mut flame = Flame::new(at, 0.5);
        let mut most = 0;
        for _ in 0..600 {
            pool.advance(1. / 60.);
            flame.tick(&mut pool, 1. / 60.);
            most = most.max(pool.alive());
        }
        assert!((12..=Flame::MOST).contains(&most), "{most}");
        assert_eq!(pool.dropped(), 0);
        // Everything drawn stays near the flame: no wider than its height, and
        // from its foot to a little over its top.
        let drawn = pool.instances(at + Vec3::Z * 5., -Vec3::Z);
        assert!(drawn.len() >= 10);
        for v in &drawn {
            let p = Vec3::from_slice(&v[..3]) - at;
            assert!(p.x.hypot(p.z) < 0.25 && (0. ..0.75).contains(&p.y), "{p}");
        }
        // The same fire at 30 and 120 frames a second has the same number alive.
        let alive = |hz| {
            let mut pool = Particles::new(64, 9);
            let mut flame = Flame::new(at, 0.5);
            burn(&mut flame, &mut pool, 4., hz);
            pool.alive()
        };
        assert_eq!(alive(30), alive(120));
        // Unusable sizes and steps do nothing.
        let mut pool = Particles::new(8, 1);
        for bad in [0., -1., f32::NAN] {
            assert_eq!(Flame::new(at, bad).tick(&mut pool, 0.1), 0);
            assert_eq!(Flame::new(at, 0.3).tick(&mut pool, bad), 0);
        }
    }
    #[test]
    fn a_carried_flame_keeps_with_its_bearer_and_flickers_as_it_did_standing() {
        let speed = Vec3::X * 4.;
        let mut pools = [Particles::new(64, 9), Particles::new(64, 9)];
        let mut flames = [Flame::new(Vec3::Y, 0.18), Flame::new(Vec3::Y, 0.18)];
        flames[1].drift = speed;
        for _ in 0..120 {
            flames[1].at += speed / 60.;
            for (pool, flame) in pools.iter_mut().zip(&mut flames) {
                pool.advance(1. / 60.);
                flame.tick(pool, 1. / 60.);
            }
        }
        let off = flames[1].at - flames[0].at;
        let look = |pool: &Particles, x: f32| pool.instances(Vec3::new(x, 1., 5.), -Vec3::Z);
        let (still, moving) = (look(&pools[0], 0.), look(&pools[1], off.x));
        assert!(still.len() >= 8 && still.len() == moving.len());
        for (a, b) in still.iter().zip(&moving) {
            let gap = Vec3::from_slice(b) - off - Vec3::from_slice(a);
            // No farther off than the way it goes in one frame.
            assert!(gap.length() <= 4. / 60. + 1e-3, "{gap}");
        }
        let [a, b] = flames.map(|f| f.light(3., Vec3::ONE));
        assert_eq!(a.color, b.color);
        assert!((b.position - a.position).distance(off) < 1e-4);
    }
    #[test]
    fn the_game_sets_the_heart_and_the_body() {
        let at = Vec3::new(3., 2., -1.);
        // What a flame draws after two seconds: [x, y, z, radius, r, g, b, a] each.
        let drawn = |set: fn(&mut Flame)| {
            let mut pool = Particles::new(64, 9);
            let mut flame = Flame::new(at, 0.9);
            set(&mut flame);
            burn(&mut flame, &mut pool, 2., 60);
            pool.instances(at + Vec3::Z * 5., -Vec3::Z)
        };
        let colours = |all: &[[f32; 8]]| {
            let mut seen: Vec<[f32; 3]> = all.iter().map(|v| [v[4], v[5], v[6]]).collect();
            seen.sort_by(|a, b| a.partial_cmp(b).unwrap());
            seen.dedup();
            seen
        };
        // As it always was: an orange body and a heart brighter than white in red and green.
        let usual = drawn(|_| {});
        let heart = Vec3::new(1.9, 0.62, 0.13) * Vec3::new(1.6, 3.5, 5.5);
        assert_eq!(colours(&usual), [[1.9, 0.62, 0.13], heart.to_array()]);
        assert_eq!(drawn(|f| (f.heart, f.heart_size) = (None, 1.)), usual);
        // A darker body takes the unset heart down with it, and a set heart stays.
        let dim = drawn(|f| f.color *= 0.5);
        assert_eq!(colours(&dim), [[0.95, 0.31, 0.065], (heart * 0.5).to_array()]);
        let set = drawn(|f| {
            f.color *= 0.5;
            f.heart = Some(Vec3::new(2., 0.5, 0.05));
        });
        assert_eq!(colours(&set), [[0.95, 0.31, 0.065], [2., 0.5, 0.05]]);
        // Only the colours moved: places, sizes and opacity are the same.
        assert_eq!(set.len(), usual.len());
        for (a, b) in set.iter().zip(&usual) {
            assert_eq!((&a[..4], a[7]), (&b[..4], b[7]));
        }
        // Half as wide a heart, and none.
        let is_heart = |v: &&[f32; 8]| v[4..7] == heart.to_array();
        let widest = |all: &[[f32; 8]]| all.iter().filter(is_heart).map(|v| v[3]).fold(0f32, f32::max);
        let small = drawn(|f| f.heart_size = 0.5);
        assert!((widest(&small) * 2. - widest(&usual)).abs() < 1e-6 && widest(&usual) > 0.3);
        let none = drawn(|f| f.heart_size = 0.);
        assert_eq!(colours(&none), [[1.9, 0.62, 0.13]]);
        assert!(none.len() < usual.len() && none.len() >= 8);
        // A heart that is no colour, or a size that is no number, is the usual one.
        assert_eq!(drawn(|f| f.heart = Some(Vec3::new(f32::NAN, 0., 0.))), usual);
        assert_eq!(drawn(|f| f.heart = Some(Vec3::new(-1., 0., 0.))), usual);
        assert_eq!(drawn(|f| f.heart_size = f32::NAN), usual);
        // The ready-made deep fire: every colour has under a third as much green as red, and next to no blue.
        let embers = drawn(|f| *f = Flame::new(f.at, f.height).embers());
        assert_eq!(colours(&embers).len(), 2);
        assert!(colours(&embers).iter().all(|c| c[1] < c[0] * 0.3 && c[2] < 0.1));
    }
    #[test]
    fn the_light_flickers_around_its_mean_and_two_fires_differ() {
        let color = Vec3::new(12., 7.5, 3.5);
        let mut pool = Particles::new(64, 1);
        let mut a = Flame::new(Vec3::new(1., 3., 2.), 0.4);
        let mut b = Flame::new(Vec3::new(9., 3., -4.), 0.4);
        let (mut low, mut high, mut sum, mut apart) = (f32::MAX, 0f32, 0., 0f32);
        for _ in 0..1200 {
            pool.advance(1. / 60.);
            a.tick(&mut pool, 1. / 60.);
            b.tick(&mut pool, 1. / 60.);
            let (la, lb) = (a.light(8., color), b.light(8., color));
            assert!((la.color / la.color.x).abs_diff_eq(color / color.x, 1e-5), "the hue holds");
            let level = la.color.x / color.x;
            (low, high, sum) = (low.min(level), high.max(level), sum + level);
            apart = apart.max((level - lb.color.x / color.x).abs());
        }
        assert!(low >= 0.85 && high <= 1.15 && high - low > 0.15, "{low} {high}");
        assert!((sum / 1200. - 1.).abs() < 0.02 && apart > 0.1, "{} {apart}", sum / 1200.);
        assert_eq!(a.light(8., color).position, Vec3::new(1., 3.2, 2.));
        a.flicker = 0.;
        assert_eq!(a.light(8., color).color, color);
    }
}
