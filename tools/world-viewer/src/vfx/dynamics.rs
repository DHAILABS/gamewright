//! Optional fixed-step particle interaction with the host world.
use super::{Handle, Vec3};
use glam::Mat4;

#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub cast: Handle,
    pub layer: usize,
    pub point: Vec3,
    pub normal: Vec3,
    pub velocity: Vec3,
}
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub fraction: f32,
    pub normal: Vec3,
}
/// Two-sided segment test against a triangle. Fractions run from zero to one.
pub fn triangle(start: Vec3, end: Vec3, [a, b, c]: [Vec3; 3]) -> Option<Hit> {
    let ab = b - a;
    let ac = c - a;
    let ray = end - start;
    let h = ray.cross(ac);
    let det = ab.dot(h);
    if det.abs() < 1e-9 {
        return None;
    }
    let q = start - a;
    let u = q.dot(h) / det;
    let v = ray.dot(q.cross(ab)) / det;
    let fraction = ac.dot(q.cross(ab)) / det;
    if u < 0. || v < 0. || u + v > 1. || !(0.0..=1.0).contains(&fraction) {
        return None;
    }
    Some(Hit {
        fraction,
        normal: ab.cross(ac).try_normalize()? * det.signum(),
    })
}
/// Previous frame's single sample wgpu depth, top-left first. Off-screen
/// particles use the host geometry query. Supply the matching projection.
pub struct Depth<'a> {
    pub view_projection: Mat4,
    pub size: [usize; 2],
    pub samples: &'a [f32],
}
impl Depth<'_> {
    pub fn sweep(&self, start: Vec3, end: Vec3) -> Option<Hit> {
        let [w, h] = self.size;
        if w.checked_mul(h)? != self.samples.len() || w < 2 || h < 2 {
            return None;
        }
        let vp = self.view_projection;
        let inv = vp.inverse();
        let distance = |p: Vec3| -> Option<(f32, usize, usize)> {
            let q = vp * p.extend(1.);
            if q.w <= 0. {
                return None;
            }
            let n = q.truncate() / q.w;
            if n.x.abs() >= 1. || n.y.abs() >= 1. || !(0.0..=1.).contains(&n.z) {
                return None;
            }
            let x = (((n.x + 1.) * 0.5 * w as f32) as usize).min(w - 1);
            let y = (((1. - n.y) * 0.5 * h as f32) as usize).min(h - 1);
            let z = self.samples[y * w + x];
            (0.0..1.).contains(&z).then_some((n.z - z, x, y))
        };
        if distance(start)?.0 > 0. || distance(end)?.0 < 0. {
            return None;
        }
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..9 {
            let mid = (lo + hi) * 0.5;
            if distance(start.lerp(end, mid))?.0 < 0. {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (_, x, y) = distance(start.lerp(end, hi))?;
        let point = |i: usize, j: usize| {
            inv.project_point3(Vec3::new(
                (2. * i as f32 + 1.) / w as f32 - 1.,
                1. - (2. * j as f32 + 1.) / h as f32,
                self.samples[j * w + i],
            ))
        };
        let p = point(x, y);
        let a = point(if x + 1 < w { x + 1 } else { x - 1 }, y) - p;
        let b = point(x, if y + 1 < h { y + 1 } else { y - 1 }) - p;
        let n = a.cross(b).try_normalize()?;
        Some(Hit {
            fraction: hi,
            normal: if n.dot(end - start) > 0. { -n } else { n },
        })
    }
}
/// World-space acceleration, sampled trilinearly with X fastest.
pub struct Flow {
    pub min: Vec3,
    pub max: Vec3,
    pub size: [usize; 3],
    pub values: Vec<Vec3>,
}
impl Flow {
    pub fn sample(&self, p: Vec3) -> Vec3 {
        let [w, h, d] = self.size;
        let uv = (p - self.min) / (self.max - self.min);
        if w < 2
            || h < 2
            || d < 2
            || w.checked_mul(h).and_then(|n| n.checked_mul(d)) != Some(self.values.len())
            || !uv.is_finite()
            || uv.min_element() < 0.
            || uv.max_element() > 1.
        {
            return Vec3::ZERO;
        }
        let q = uv * Vec3::new((w - 1) as f32, (h - 1) as f32, (d - 1) as f32);
        let (x, y, z) = (
            (q.x as usize).min(w - 2),
            (q.y as usize).min(h - 2),
            (q.z as usize).min(d - 2),
        );
        let f = q - Vec3::new(x as f32, y as f32, z as f32);
        let pair = |index: usize| self.values[index].lerp(self.values[index + 1], f.x);
        let row = |k| {
            let index = (k * h + y) * w + x;
            pair(index).lerp(pair(index + w), f.y)
        };
        row(z).lerp(row(z + 1), f.z)
    }
}
#[derive(Default)]
pub struct Dynamics<'a> {
    pub floor: Option<&'a dyn Fn(f32, f32) -> f32>,
    /// Sweep from old to predicted position. Return the closest surface.
    pub sweep: Option<&'a dyn Fn(Vec3, Vec3) -> Option<Hit>>,
    pub acceleration: Option<&'a dyn Fn(Vec3) -> Vec3>,
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfx::{Effect, Vfx};
    #[test]
    fn depth_and_triangle_agree() {
        let depth = Depth {
            view_projection: Mat4::IDENTITY,
            size: [4, 4],
            samples: &[0.5; 16],
        };
        let a = Vec3::Z * 0.1;
        let b = Vec3::Z * 0.9;
        let face = [
            Vec3::new(-1., -1., 0.5),
            Vec3::new(1., -1., 0.5),
            Vec3::new(0., 1., 0.5),
        ];
        let g = triangle(a, b, face).unwrap();
        let d = depth.sweep(a, b).unwrap();
        assert_eq!(g.normal, d.normal);
        assert!((g.fraction - d.fraction).abs() < 0.003);
        assert!(depth.sweep(b, a).is_none());
        assert!(depth.sweep(a, Vec3::X * 2.).is_none());
        let fx =
            Effect::parse(r#"{"layers":[{"offset":[0,0,0.1],"velocity":[0,0,4],"bounce":0.5}]}"#)
                .unwrap();
        let mut v = Vfx::default();
        let id = v.play(&fx, Vec3::ZERO, Vec3::ZERO, 4).unwrap();
        let mut hits = vec![];
        v.advance_in(
            0.2,
            Dynamics {
                sweep: Some(&|a, b| depth.sweep(a, b)),
                ..Default::default()
            },
            |e| hits.push(e),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].cast, id);
        assert!((hits[0].point.z - 0.5).abs() < 0.001);
        assert!(v.casts[0].particles[0].v.z < 0.);
    }
    #[test]
    fn wind_interpolates_and_accelerates() {
        let f = Flow {
            min: Vec3::ZERO,
            max: Vec3::ONE,
            size: [2; 3],
            values: (0..8).map(|i| Vec3::X * i as f32).collect(),
        };
        assert_eq!(f.sample(Vec3::splat(0.5)), Vec3::X * 3.5);
        assert_eq!(f.sample(Vec3::ONE), Vec3::X * 7.);
        assert_eq!(f.sample(-Vec3::ONE), Vec3::ZERO);
        let fx = Effect::parse(r#"{"layers":[{"offset":[0.5,0.5,0.5]}]}"#).unwrap();
        let mut v = Vfx::default();
        v.play(&fx, Vec3::ZERO, Vec3::ZERO, 4);
        v.advance_in(
            0.25,
            Dynamics {
                acceleration: Some(&|p| f.sample(p)),
                ..Default::default()
            },
            |_| {},
        );
        assert!(v.casts[0].particles[0].p.x > 0.6);
    }
}
