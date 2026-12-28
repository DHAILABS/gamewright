//! The last parameter selects a ribbon section (0), splash spray (1), a detached drop (2), a great fall
//! seen across the land (3) or the wet rock beside it (4).
//! Time along the ribbon is flight time, so a texture moving one second per
//! second accelerates with the water without integrating a velocity in WGSL.
use glam::{Vec3, vec3};

const G: f32 = 9.81;
const SEGMENTS: usize = 32;
pub(crate) type Quad = [[f32; 4]; 5];

#[derive(Clone, Copy)]
pub(crate) struct Fall {
    pub start: Vec3,
    pub run: Vec3,
    pub foot: Vec3,
    pub right: Vec3,
    pub velocity: Vec3,
    pub width: f32,
    pub seed: u32,
    pub mist: f32,
    pub churn: bool,
    pub seconds: f32,
}

/// Time to reach a horizontal surface, including the chute's launch slope.
pub(crate) fn flight(drop: f32, vy: f32) -> f32 {
    let h = drop.max(0.001);
    let root = (vy * vy + 2. * G * h).sqrt();
    if vy < 0. { 2. * h / (root - vy) } else { (root + vy) / G }
}

fn breakup(drop: f32) -> f32 {
    ((drop - 3.) / 12.).clamp(0., 1.)
}

impl Fall {
    fn lip(self) -> Vec3 {
        self.start + self.run
    }

    fn time(self) -> f32 {
        flight(self.lip().y - self.foot.y, self.velocity.y)
    }

    // Negative time on the chute, zero at the lip, one at the foot.
    fn run_time(self) -> f32 {
        self.run.length() / self.velocity.length().max(1.5)
    }

    pub fn point(self, u: f32) -> Vec3 {
        if u < 0. {
            return self.lip() + self.run * (u * self.time() / self.run_time());
        }
        // A constant acceleration corrects the endpoint without changing
        // the launch velocity. With an inferred foot it is just gravity.
        let delta = self.foot - self.lip();
        let p = self.lip() + delta * (u * u) + self.velocity * (self.time() * u * (1. - u));
        let h = self.lip().y - p.y;
        let wave = h * 0.95 - self.seconds * 1.65 + self.phase() * std::f32::consts::TAU;
        let sway = 0.032 * h * breakup(h).sqrt() * ((1. - u) * 10.).min(1.);
        // Include motion normal to the sheet so it moves even edge-on.
        let forward = self.right.cross(Vec3::Y);
        p + sway * (self.right * wave.sin() + forward * (wave * 0.71).cos() * 0.55)
    }

    fn phase(self) -> f32 {
        (self.seed.wrapping_mul(2654435761) >> 8) as f32 / 16777216.
    }

    fn churn_radius(self) -> f32 {
        let height = ((self.lip().y - self.foot.y) / 2.).clamp(0., 1.);
        // The entire foam profile, including core and thread reach, is
        // expressed in units of this radius in impact_foam.
        let small = 0.5 * self.width;
        small + (0.55 + 0.65 * self.width) * height.powf(1.5)
    }

    fn append(self, out: &mut Vec<Quad>) {
        let time = self.time();
        let height = self.lip().y - self.foot.y;
        let phase = self.phase();
        let segments = SEGMENTS.max((height * 6.).min(256.) as usize);
        let forward = self.right.cross(Vec3::Y);
        let angle = |v: Vec3| v.y.atan2(v.dot(forward));
        let mut a = self.lip().extend(0.);
        let mut slope = angle(self.velocity);
        let mut broken = 0.;
        let axis = self.right.extend(self.width).to_array();
        let params = [time, phase, self.seconds, 0.];
        if self.run != Vec3::ZERO {
            // Share the exact lip position, normal and texture time.
            slope = angle(self.run);
            let start = self.point(-self.run_time() / time);
            out.push([start.extend(-self.run_time() / time).to_array(), a.to_array(),
                      axis, params, [slope, slope, 0., 0.]]);
        }
        for i in 1..=segments {
            let u = i as f32 / segments as f32;
            let b = self.point(u).extend(u);
            let next = angle(b.truncate() - a.truncate());
            let gaps = breakup(self.lip().y - b.y);
            out.push([a.to_array(), b.to_array(), axis, params, [slope, next, broken, gaps]]);
            a = b;
            slope = next;
            broken = gaps;
        }

        // Stagger seeded ballistic sprays across the full width of the foot.
        // Each drop lives until it hits the surface again.
        let mut seed = self.seed;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        };
        let count = (self.width * self.mist * 160.).round().min(512.) as usize;
        for _ in 0..count {
            let (x, z) = (random() * std::f32::consts::TAU).sin_cos();
            let source = self.foot + self.right * ((random() - 0.5) * self.width);
            let lift = (1. + 3. * random().powi(2)) * (0.65 + 0.55 * self.mist);
            let t = (2. * lift / G) * (self.seconds * G / (2. * lift) + random()).fract();
            let v = vec3(x, 0., z) * (0.55 + random() * 2.) + Vec3::Y * lift;
            let p = source + v * t - Vec3::Y * (0.5 * G * t * t);
            let velocity = v - Vec3::Y * (G * t);
            let r = 0.0035 + random().powi(2) * 0.011;
            out.push([
                p.extend(r).to_array(), velocity.extend(0.).to_array(),
                [0.; 4], [0., 0., 0., 1.], [0.; 4],
            ]);
        }

        // Each drop has a stable detachment threshold. Raise the fraction
        // released with distance, compensating for faster flight near the foot.
        let count = (self.width * (height - 5.) * breakup(height) * 80.).clamp(0., 1024.) as usize;
        for _ in 0..count {
            let u = (self.seconds / time + random()).fract();
            let centre = self.point(u);
            let gaps = breakup(self.lip().y - centre.y);
            let across = (random() - 0.5) * self.width;
            let depth = (random() - 0.5) * 0.65;
            let radius = 0.002 + 0.008 * random().powi(2);
            let fade = ((u * gaps - 0.9 * random()) * 10.).clamp(0., 1.);
            if fade == 0. { continue; }
            let p = centre + self.right * across + forward * (depth * gaps);
            // Sample the actual path, including sway and separation in depth.
            let dt = (u * time).min(0.005);
            let prior = self.point((u - dt / time).max(0.));
            let spread = gaps - breakup(self.lip().y - prior.y);
            let velocity = (centre - prior + forward * (depth * spread)) / dt;
            let stretch = (3. + 0.1 * velocity.length()).min(5.);
            out.push([p.extend(radius).to_array(), velocity.extend(0.).to_array(),
                      [0.; 4], [0.38 * fade, stretch, 0., 2.], [0.; 4]]);
        }
    }
}

/// A waterfall hundreds of metres high, seen across the land: a veil over the rock from row to row.
#[derive(Clone, Debug, PartialEq)]
pub struct Veil {
    /// From the lip down: the middle of a row and its width, metres.
    pub rows: Vec<[f32; 4]>,
    /// The way across it, a unit vector.
    pub across: Vec3,
    pub seed: u32,
}
impl Veil {
    fn append(&self, seconds: f32, out: &mut Vec<Quad>) {
        let middle = |r: &[f32; 4]| vec3(r[0], r[1], r[2]);
        let mut down = vec![0.];
        for r in self.rows.windows(2) { down.push(down[down.len() - 1] + middle(&r[0]).distance(middle(&r[1]))); }
        let (whole, lip) = (down[down.len() - 1].max(1.), self.rows.first().map_or(1., |r| r[3]));
        let own = (self.seed.wrapping_mul(2654435761) >> 8) as f32 / 16777216.;
        // The wet rock lies under the water.
        for kind in [4., 3.] {
            for (r, d) in self.rows.windows(2).zip(down.windows(2)) {
                out.push([
                    middle(&r[0]).extend(d[0]).to_array(), middle(&r[1]).extend(d[1]).to_array(),
                    self.across.extend(r[0][3]).to_array(), [lip, own, seconds, kind], [r[1][3], d[0] / whole, d[1] / whole, 0.],
                ]);
            }
        }
    }
}

impl super::Vfx {
    /// The great falls of the land, until others are set. `seconds` moves the water.
    pub fn pour(&mut self, veils: &std::sync::Arc<[Veil]>, seconds: f64) {
        // The streaks come round again after an hour, so the shader's numbers stay small.
        self.veils = (veils.clone(), (seconds % 3600.) as f32);
    }
    pub(crate) fn fall_quads(&self, eye: Vec3) -> Vec<Quad> {
        let mut falls = self.falls.clone();
        falls.sort_by(|a, b| b.lip().distance_squared(eye).total_cmp(&a.lip().distance_squared(eye)));
        let mut quads = Vec::new();
        for veil in self.veils.0.iter() { veil.append(self.veils.1, &mut quads); }
        for fall in falls {
            fall.append(&mut quads);
        }
        quads
    }

    /// Four centre/radius vectors followed by their strengths.
    pub(crate) fn churn(&self, eye: Vec3) -> [[f32; 4]; 5] {
        let mut water: Vec<_> = self.falls.iter().filter(|f| f.churn).collect();
        water.sort_by(|a, b| a.foot.distance_squared(eye).total_cmp(&b.foot.distance_squared(eye)));
        let mut points = [[0.; 4]; 5];
        for (i, f) in water.into_iter().take(4).enumerate() {
            points[i] = f.foot.extend(f.churn_radius()).to_array();
            points[4][i] = (0.65 + 0.1 * (f.lip().y - f.foot.y)).clamp(0.4, 1.)
                * (0.08 + 1.84 * f.mist).min(1.);
        }
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fall(height: f32, width: f32) -> Fall {
        Fall {
            start: Vec3::Y * height, run: Vec3::ZERO, foot: Vec3::Z,
            right: Vec3::X, velocity: Vec3::Z * 0.5,
            width, mist: 0., seed: 7, seconds: 1.2, churn: true,
        }
    }

    #[test]
    fn churn_and_thread_reach_follow_height_width_and_mist() {
        let mut vfx = crate::vfx::Vfx::default();
        let mut profile = |height, width, mist| {
            vfx.falls = vec![Fall { mist, ..fall(height, width) }];
            let churn = vfx.churn(Vec3::ZERO);
            // Largest expanded cell in foam_piece, in metres.
            let radius = churn[0][3];
            let cell = radius * 0.09 * (1. + 0.36 * 0.5 / 0.8);
            assert!(cell < radius / 8.);
            (radius, cell, churn[4][0])
        };
        let step = profile(0.5, 1.1, 0.18);
        let big = profile(2.3, 1.1, 0.5);
        let wide = profile(2.3, 1.6, 0.5);
        assert!(step.0 * 2. < 1.5 && step.0 < big.0 * 0.45);
        assert!(step.1 < big.1 * 0.45 && big.1 < wide.1 && big.0 < wide.0);
        assert!((big.0 - (0.55 + 1.15 * 1.1)).abs() < 1e-5);
        assert!(profile(0.5, 1.1, 0.).2 < 0.1 && step.2 < big.2);
    }

    #[test]
    fn long_sheet_loses_water_to_drops_and_sways_in_both_axes() {
        let f = fall(18., 0.8);
        let mut quads = vec![];
        f.append(&mut quads);
        let (sheet, drops) = quads.split_at(quads.partition_point(|q| q[3][3] == 0.));
        assert_eq!(breakup(3.), 0.);
        assert!(breakup(6.) < breakup(12.));
        assert!(sheet.windows(2).all(|q| q[0][4][3] <= q[1][4][3]));
        assert_eq!(sheet.last().unwrap()[4][3], 1.);
        assert!(drops.len() > 100 && drops.iter().all(|q| q[0][1] < 15. && q[1][1] < 0.));
        let other = Fall { seed: 8, ..f };
        let later = Fall { seconds: 1.7, ..f };
        let p = f.point(0.8);
        assert_ne!(p.x, other.point(0.8).x);
        assert_ne!(p.z, later.point(0.8).z);
        assert_eq!(f.point(1.), f.foot);
    }

    #[test]
    fn detached_drops_are_small_translucent_and_denser_near_the_foot() {
        let mut f = Fall { mist: 0.42, ..fall(18., 0.8) };
        let mut thirds = [0; 3];
        let mut quads = vec![];
        for frame in 0..12 {
            f.seconds = frame as f32 * f.time() / 12.;
            quads.clear();
            f.append(&mut quads);
            assert_eq!(quads.iter().filter(|q| q[3][3] == 1.).count(), 54); // spray
            for q in quads.iter().filter(|q| q[3][3] == 2.) {
                let [alpha, stretch, ..] = q[3];
                assert!((0.004..=0.020).contains(&(2. * q[0][3])));
                assert!((3.0..=5.).contains(&stretch) && alpha > 0. && alpha <= 0.38);
                assert!(q[1][1] < 0.);
                thirds[(q[0][1] / 6.) as usize] += 1;
            }
        }
        assert!(thirds[0] > thirds[1] && thirds[1] > thirds[2], "{thirds:?}");
    }

    #[test]
    fn run_and_sheet_share_position_width_normal_and_streak_phase() {
        let run = vec3(0., -3., 4.);
        let f = Fall { run, velocity: run.normalize() * 2., ..fall(6., 1.2) };
        let mut quads = vec![];
        f.append(&mut quads);
        let (chute, first) = (quads[0], quads[1]);
        let start = chute[0][3];
        assert!(f.point(start).abs_diff_eq(f.start, 1e-5));
        assert!(f.point(start * 0.5).abs_diff_eq(f.start + run * 0.5, 1e-5));
        assert_eq!(chute[1], (f.start + run).extend(0.).to_array());
        assert_eq!(chute[1], first[0]);
        assert_eq!(chute[2..4], first[2..4]);
        assert_eq!(chute[4][1], first[4][0]);
        assert_eq!(chute[4][3], first[4][2]);
    }
}
