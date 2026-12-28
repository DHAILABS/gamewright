//! Game camera poses in metres and vertical degrees.
use glam::Vec3;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Shot {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov: f32,
}
impl Shot {
    pub fn orbit(target: Vec3, yaw: f32, pitch: f32, distance: f32, fov: f32) -> Self {
        let (y, x) = yaw.to_radians().sin_cos();
        let (up, r) = pitch.clamp(-89.9, 89.9).to_radians().sin_cos();
        Self {
            eye: target + distance * Vec3::new(r * x, up, r * y),
            target,
            fov,
        }
    }
    pub fn blend(self, to: Self, weight: f32) -> Self {
        let a = weight.clamp(0., 1.);
        Self {
            eye: self.eye.lerp(to.eye, a),
            target: self.target.lerp(to.target, a),
            fov: self.fov + (to.fov - self.fov) * a,
        }
    }
    /// Pass a sphere sweep returning the clear fraction from target towards eye.
    pub fn follow(
        self,
        to: Self,
        dt: f32,
        half_life: f32,
        shake: Vec3,
        reduce_motion: bool,
        mut sweep: impl FnMut(Vec3, Vec3) -> Option<f32>,
    ) -> Option<Self> {
        if !dt.is_finite() || dt < 0. || !half_life.is_finite() || half_life < 0. {
            return None;
        }
        let mut next = self.blend(
            to,
            if half_life == 0. {
                1.
            } else {
                1. - (-dt / half_life).exp2()
            },
        );
        if !reduce_motion {
            next.eye += shake
        }
        let d = next.eye - next.target;
        if !next.target.is_finite() || !d.is_finite() || !(1. ..179.).contains(&next.fov) {
            return None;
        }
        let fraction = sweep(next.target, d).unwrap_or(1.).clamp(0., 1.);
        next.eye = next.target + d * fraction;
        ((next.eye - next.target).cross(Vec3::Y).length_squared() > 1e-10).then_some(next)
    }
}
pub struct Rail(Vec<(f32, Shot)>);
impl Rail {
    pub fn new(keys: Vec<(f32, Shot)>) -> Option<Self> {
        (!keys.is_empty()
            && keys.windows(2).all(|p| p[0].0 < p[1].0)
            && keys.iter().all(|(t, s)| {
                t.is_finite()
                    && s.follow(*s, 0., 0., Vec3::ZERO, true, |_, _| None)
                        .is_some()
            }))
        .then_some(Self(keys))
    }
    /// Cubic Hermite flight, with shared time-aware tangents at interior keys.
    /// The end tangents follow the adjacent segment. Unequal spacing controls speed.
    pub fn through(&self, t: f32) -> Shot {
        let keys = &self.0;
        let k = keys.partition_point(|x| x.0 <= t);
        if k == 0 || k == keys.len() {
            return self.at(t);
        }
        let (a, p) = keys[k - 1];
        let (b, q) = keys[k];
        if t == a {
            return p;
        }
        let (lo, left) = keys[k.saturating_sub(2)];
        let (hi, right) = keys[(k + 1).min(keys.len() - 1)];
        let dt = b - a;
        let u = (t - a) / dt;
        let h = u * u * (3. - 2. * u);
        let m = u * (1. - u) * (1. - u) * (dt / (b - lo));
        let n = u * u * (u - 1.) * (dt / (hi - a));
        let interpolate = |get: fn(Shot) -> Vec3| {
            get(p).lerp(get(q), h) + (get(q) - get(left)) * m + (get(right) - get(p)) * n
        };
        let fov = p.fov + (q.fov - p.fov) * h + (q.fov - left.fov) * m + (right.fov - p.fov) * n;
        Shot {
            eye: interpolate(|s| s.eye),
            target: interpolate(|s| s.target),
            fov: fov.clamp(1., 178.99998),
        }
    }
    /// Ease to a stop at every key.
    pub fn at(&self, t: f32) -> Shot {
        let k = self.0.partition_point(|x| x.0 <= t);
        if k == 0 {
            return self.0[0].1;
        }
        let (a, from) = self.0[k - 1];
        let Some(&(b, to)) = self.0.get(k) else {
            return from;
        };
        let w = (t - a) / (b - a);
        from.blend(to, w * w * (3. - 2. * w))
    }
}
#[test]
fn cinematic_follows_subject_and_clips_obstruction() {
    let a = Shot::orbit(Vec3::ZERO, 0., 0., 4., 60.);
    let b = Shot::orbit(Vec3::X, 0., 0., 6., 90.);
    let shot = Rail::new(vec![(0., a), (2., b)]).unwrap().at(1.);
    assert_eq!(shot.fov, 75.);
    let camera = a
        .follow(b, 1., 1., Vec3::Y, true, |_, _| Some(0.5))
        .unwrap();
    assert_eq!(camera.eye, Vec3::X * 3.);
    assert_eq!(camera.target, shot.target);
}

#[test]
fn through_keeps_velocity_on_unequal_intervals() {
    let shot = |x| Shot::orbit(Vec3::X * x, 90., 0., 5., 55. + x);
    let rail = Rail::new(vec![(0., shot(0.)), (1., shot(2.)), (4., shot(5.))]).unwrap();
    assert_eq!(rail.through(1.), shot(2.));
    assert_eq!(rail.through(9.), shot(5.));
    for dt in [-0.001, 0.001] {
        let slope = (rail.through(1. + dt).eye.x - 2.) / dt;
        assert!((slope - 1.25).abs() < 0.005, "{slope}");
    }
}
