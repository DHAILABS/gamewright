//! Local atmosphere in metres, seconds and linear light. Weather samples come
//! from the host. Precipitation wraps around the eye in world coordinates.
mod climate;
pub use climate::{Climate,Sky};
mod roof;
use glam::{DVec3, Vec2, Vec3};
pub use roof::Roof;
use roof::Shelter;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum Fall {
    #[default]
    Dry,
    Drizzle,
    Rain,
    Hail,
    Sleet,
    Snow,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Sample {
    pub cloud: f32,
    pub fog: f32,
    pub rate_mm_h: f32,
    pub kind: Fall,
    /// Horizontal velocity towards +X and +Z, metres per second.
    pub wind: Vec2,
}

impl Sample {
    /// Interpolate magnitudes and the wind vector. The current precipitation
    /// kind stays authoritative until the next sample.
    pub fn blend(self, next: Self, t: f32) -> Self {
        if !t.is_finite() || t <= 0. || !next.valid() {
            return self;
        }
        if t >= 1. {
            return next;
        }
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            cloud: mix(self.cloud, next.cloud),
            fog: mix(self.fog, next.fog),
            rate_mm_h: mix(self.rate_mm_h, next.rate_mm_h),
            wind: self.wind.lerp(next.wind, t),
            kind: self.kind,
        }
    }
    fn valid(self) -> bool {
        (0.0..=1.0).contains(&self.cloud)
            && (0.0..=1.0).contains(&self.fog)
            && (0.0..=1000.0).contains(&self.rate_mm_h)
            && self.wind.is_finite()
            && self.wind.length() <= 150.
    }
    fn velocity(self) -> Vec3 {
        let (speed, carry) = match self.kind {
            Fall::Dry => (0., 0.),
            Fall::Drizzle => (3., 0.75),
            Fall::Rain => (9., 0.5),
            Fall::Hail => (16., 0.25),
            Fall::Sleet => (5., 0.65),
            Fall::Snow => (1.45, 0.85),
        };
        Vec3::new(self.wind.x * carry, -speed, self.wind.y * carry)
    }
}
const SIDE: f32 = 24.;
const CAP: usize = 6000;
#[derive(Default)]
pub struct Atmosphere {
    state: Sample,
    drift: DVec3,
    seeds: Vec<Vec3>,
    shelters: Vec<Shelter>,
}
impl Atmosphere {
    pub fn set(&mut self, s: Sample) -> Result<(), &'static str> {
        if !s.valid() {
            return Err("invalid atmosphere sample");
        }
        self.state = s;
        Ok(())
    }
    /// Update after camera motion. Instances use `[x,y,z,scale,yaw_radians]`.
    pub fn shelters<'a>(
        &mut self,
        eye: Vec3,
        instances: impl Iterator<Item = (&'a Roof, [f32; 5])>,
    ) {
        self.shelters.clear();
        if self.falling() {
            self.shelters
                .extend(instances.filter_map(|(roof, pose)| Shelter::new(eye, roof, pose)));
        }
    }
    pub fn covered(&self, p: Vec3) -> bool {
        self.shelters.iter().any(|s| s.blocks(p))
    }
    pub fn sample(&self) -> Sample {
        self.state
    }
    pub fn advance(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0. {
            self.drift = (self.drift + self.state.velocity().as_dvec3() * f64::from(dt))
                .rem_euclid(DVec3::splat(SIDE as f64));
        }
        let target = self.count();
        if target > self.seeds.len() {
            let mut state = 0xe8a1b977_u32;
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 8) as f32 * (SIDE / 16777216.)
            };
            self.seeds = (0..CAP)
                .map(|_| Vec3::new(next(), next(), next()))
                .collect();
        }
    }
    fn count(&self) -> usize {
        if self.state.kind == Fall::Dry {
            return 0;
        }
        (1850. * self.state.rate_mm_h.sqrt()).min(CAP as f32) as usize
    }
    pub(crate) fn falling(&self) -> bool {
        self.count() != 0
    }
    pub(crate) fn uniforms(&self) -> [f32; 8] {
        let s = self.state;
        let damp = if self.falling() {
            (s.rate_mm_h.sqrt() * 0.11).min(0.45)
        } else {
            0.
        };
        let shutter = match s.kind {
            Fall::Rain => 0.024,
            Fall::Drizzle => 0.013,
            Fall::Sleet => 0.011,
            _ => 0.,
        };
        let trail = s.velocity() * shutter;
        [
            s.cloud,
            s.fog.max(damp),
            damp,
            0.,
            trail.x,
            trail.y,
            trail.z,
            0.,
        ]
    }
    pub(crate) fn append(
        &self,
        vertices: &mut Vec<[f32; 8]>,
        eye: Vec3,
        forward: Vec3,
        night: f32,
    ) {
        let (width, alpha) = match self.state.kind {
            Fall::Dry => return,
            Fall::Drizzle => (0.012, 0.30),
            Fall::Rain => (0.014, 0.5),
            Fall::Snow => (0.035, 0.92),
            Fall::Hail => (0.028, 0.78),
            Fall::Sleet => (0.022, 0.63),
        };
        let light = 1. - 0.74 * night.clamp(0., 1.);
        let color = Vec3::new(0.81, 0.90, 1.) * light;
        let origin = self.drift.as_vec3() - eye + Vec3::splat(SIDE * 0.5);
        let edge = Vec3::splat(SIDE * 0.5);
        for seed in self.seeds.iter().take(self.count()) {
            let p = (*seed + origin).rem_euclid(Vec3::splat(SIDE)) - edge;
            let z = forward.dot(p);
            if z < 0.55 || p.length_squared() > 121. || z * z * 3.8 < p.length_squared() {
                continue;
            }
            let fade = ((11. - p.length()) * 0.4).clamp(0., 1.) * ((z - 0.55) * 1.75).min(1.);
            let pos = eye + p;
            if self.covered(pos) {
                continue;
            }
            vertices.push([
                pos.x,
                pos.y,
                pos.z,
                -width,
                color.x,
                color.y,
                color.z,
                alpha * fade,
            ]);
        }
    }
}

#[test]
fn weather_is_bounded_stable_and_independent_of_frame_rate() {
    let mut a = Atmosphere::default();
    let s = Sample {
        wind: Vec2::new(4., -3.),
        kind: Fall::Rain,
        rate_mm_h: 12.,
        ..Default::default()
    };
    a.set(s).unwrap();
    assert!(a.set(Sample { fog: f32::NAN, ..s }).is_err());
    assert_eq!(a.sample(), s);
    let mut b = Atmosphere::default();
    b.set(s).unwrap();
    for _ in 0..60 {
        a.advance(1. / 60.)
    }
    b.advance(1.);
    let frame = |a: &Atmosphere, eye| {
        let mut v = vec![];
        a.append(&mut v, eye, Vec3::Z, 0.);
        v
    };
    let p = frame(&a, Vec3::ZERO);
    assert!(p.len() > 100 && p.len() < CAP);
    for q in [frame(&b, Vec3::ZERO), frame(&b, Vec3::X * 0.0001)] {
        assert_eq!(p.len(), q.len());
        for (a, b) in p.iter().zip(q) {
            assert!(Vec3::from_slice(a).distance(Vec3::from_slice(&b)) < 0.00001)
        }
    }
    b.set(Sample::default()).unwrap();
    assert!(frame(&b, Vec3::ZERO).is_empty());
}
