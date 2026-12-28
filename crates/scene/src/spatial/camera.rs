//! Third-person camera obstruction along a straight path, in Y-up space.
//! `Near` holds the bodies one frame's several casts share.
//! An upright cylinder sweeps continuously against placed bodies. The height
//! callback is a separate, sampled surface and may reject unloaded positions.
use super::Spatial;
use crate::Body;
use glam::{Vec2, Vec3, Vec3Swizzles};

#[derive(Clone, Copy)]
pub struct CameraProbe {
    pub radius: f32,
    pub half_height: f32,
    pub ground_gap: f32,
    pub sample_spacing: f32,
    /// Distance to keep in front of a hit, in world units.
    pub margin: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstruction {
    Solid,
    Ground,
    Unloaded,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearance {
    pub fraction: f32,
    pub cause: Option<Obstruction>,
    pub candidates: usize,
    pub samples: usize,
}

/// A body beside the path, and how much of the probe fits between it and the path's start.
#[derive(Clone, Copy, Debug)]
pub struct Near {
    footprint: crate::Rect,
    heights: [f32; 2],
    radius: f32,
    half_height: f32,
}

impl Near {
    /// Whether the probe at `at` touches it.
    pub fn holds(&self, at: Vec3) -> bool {
        at.y > self.heights[0] - self.half_height && at.y < self.heights[1] + self.half_height
            && self.footprint.touches(at.xz(), self.radius)
    }
}

impl CameraProbe {
    /// The bodies a cast from `from` along `reach` can meet, whatever its slope. A path that
    /// begins closer to a body than the probe is wide keeps the gap it has there: the head of
    /// someone against a wall does not stop its own camera, and the wall still does. A body
    /// round the start itself hides nothing and is left out, and so is one that does not `counts`.
    pub fn near<T>(
        self,
        world: &Spatial<T>,
        mask: u32,
        from: Vec3,
        reach: Vec2,
        counts: impl Fn(&Body<T>) -> bool,
    ) -> Vec<Near> {
        let mut out = Vec::new();
        const LEAST: f32 = 0.01;
        let start = from.xz();
        let pad = Vec2::splat(self.radius);
        let (lo, hi) = (start.min(start + reach) - pad, start.max(start + reach) + pad);
        for body in world.query(lo, hi, mask).filter(|b| counts(b)) {
            let shape = body.footprint;
            if !shape.touches(start, self.radius) && shape.cast_disk(start, reach, self.radius).is_none() {
                continue;
            }
            let aside = shape.distance_to(start);
            let above = (body.heights[0] - from.y).max(from.y - body.heights[1]);
            let mut near = Near {
                footprint: shape,
                heights: body.heights,
                radius: self.radius,
                half_height: self.half_height,
            };
            if aside < self.radius && above < self.half_height {
                if aside > 0. {
                    near.radius = (aside * 0.9).max(LEAST);
                } else if above > 0. {
                    near.half_height = above * 0.9;
                } else {
                    continue;
                }
            }
            out.push(near);
        }
        out
    }

    fn solid(self, body: &Near, from: Vec3, delta: Vec3) -> Option<f32> {
        let probe = Self { radius: body.radius, half_height: body.half_height, ..self };
        probe.meets(body.footprint, body.heights, from, delta)
    }
    fn meets(self, shape: crate::Rect, heights: [f32; 2], from: Vec3, delta: Vec3) -> Option<f32> {
        let lo = heights[0] - self.half_height;
        let hi = heights[1] + self.half_height;
        let (start, end) = if delta.y == 0. {
            if from.y < lo || from.y > hi {
                return None;
            }
            (0., 1.)
        } else {
            let a = (lo - from.y) / delta.y;
            let b = (hi - from.y) / delta.y;
            (a.min(b).max(0.), a.max(b).min(1.))
        };
        if start > end {
            return None;
        }
        let p = from.xz() + delta.xz() * start;
        if shape.touches(p, self.radius) {
            return Some(start);
        }
        let leg = delta.xz() * (end - start);
        let hit = shape.cast_disk(p, leg, self.radius)?;
        Some(start + hit.fraction * (end - start))
    }

    /// Return None for invalid arguments or a path requiring over 4096 samples.
    /// The fraction includes the requested margin. Chain clear segments in order
    /// when a zoom path changes direction.
    pub fn cast<T>(
        self,
        world: &Spatial<T>,
        mask: u32,
        from: Vec3,
        to: Vec3,
        mut height: impl FnMut(Vec2) -> Option<f32>,
    ) -> Option<Clearance> {
        let pad = Vec2::splat(self.radius);
        let bodies = world.query(from.xz().min(to.xz()) - pad, from.xz().max(to.xz()) + pad, mask);
        let hits = bodies.map(|b| self.meets(b.footprint, b.heights, from, to - from));
        self.sweep(hits, from, to, &|_| self.ground_gap, &mut height)
    }
    /// As `cast`, against the bodies `near` gathered. They must have been gathered from the
    /// start of the whole path. `from` to `to` may be a later leg of it, `before` metres on. The
    /// gap over the ground grows over the path's first metre: a head just over a ledge does not
    /// stop its own camera either.
    pub fn cast_near<'a>(
        self,
        near: impl IntoIterator<Item = &'a Near>,
        [from, to]: [Vec3; 2],
        before: f32,
        height: &mut dyn FnMut(Vec2) -> Option<f32>,
    ) -> Option<Clearance> {
        let gap = |metres: f32| self.ground_gap * (before + metres).min(1.);
        self.sweep(near.into_iter().map(|b| self.solid(b, from, to - from)), from, to, &gap, height)
    }
    fn sweep(
        self,
        hits: impl Iterator<Item = Option<f32>>,
        from: Vec3,
        to: Vec3,
        gap: &dyn Fn(f32) -> f32,
        height: &mut dyn FnMut(Vec2) -> Option<f32>,
    ) -> Option<Clearance> {
        if !from.is_finite()
            || !to.is_finite()
            || self.radius <= 0.
            || self.sample_spacing <= 0.
            || [
                self.radius,
                self.half_height,
                self.ground_gap,
                self.sample_spacing,
                self.margin,
            ]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.)
        {
            return None;
        }
        let delta = to - from;
        let length = delta.length();
        let steps = (length / self.sample_spacing).ceil().max(1.);
        if steps > 4096. {
            return None;
        }
        let mut result = Clearance {
            fraction: 1.,
            cause: None,
            candidates: 0,
            samples: 0,
        };
        for hit in hits {
            result.candidates += 1;
            if let Some(fraction) = hit.filter(|f| *f <= result.fraction) {
                result.fraction = fraction;
                result.cause = Some(Obstruction::Solid);
            }
        }
        let mut check = |f: f32| {
            result.samples += 1;
            let pos = from + delta * f;
            match height(pos.xz()) {
                Some(h) if h.is_finite() => {
                    (pos.y < h + gap(f * length)).then_some(Obstruction::Ground)
                }
                _ => Some(Obstruction::Unloaded),
            }
        };
        let mut clear = 0.;
        let count = (result.fraction * steps).ceil() as usize;
        for i in 0..=count {
            let mut f = (i as f32 / steps).min(result.fraction);
            if let Some(cause) = check(f) {
                result.cause = Some(cause);
                if i != 0 {
                    for _ in 0..8 {
                        let mid = (f + clear) * 0.5;
                        if let Some(hit) = check(mid) {
                            f = mid;
                            result.cause = Some(hit);
                        } else {
                            clear = mid;
                        }
                    }
                }
                result.fraction = clear;
                break;
            }
            clear = f;
        }
        if result.cause.is_some() && length > 0. {
            result.fraction = (result.fraction - self.margin / length).max(0.);
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;
    use glam::{vec2, vec3};
    const CAMERA: CameraProbe = CameraProbe {
        radius: 0.18,
        half_height: 0.15,
        ground_gap: 0.23,
        sample_spacing: 0.14,
        margin: 0.,
    };
    fn wall() -> Body<()> {
        Body {
            footprint: Rect {
                center: vec2(2., 0.),
                axis: Vec2::X,
                half: vec2(0.005, 1.),
            },
            heights: [1., 2.],
            target: None,
        }
    }
    #[test]
    fn vertical_interval_and_layers_are_respected() {
        let mut scene = Spatial::default();
        scene.insert(2, wall());
        let cast = |a, b, mask| CAMERA.cast(&scene, mask, a, b, |_| Some(-1.)).unwrap();
        let a = vec3(0., 1.5, 0.);
        let b = vec3(5., 1.5, 0.);
        let hit = cast(a, b, 2);
        assert_eq!(hit.cause, Some(Obstruction::Solid));
        assert!((hit.fraction * 5. - 1.815).abs() < 0.0001);
        assert_eq!(hit.candidates, 1);
        assert_eq!(cast(a, b, 1).fraction, 1.);
        assert_eq!(cast(a - Vec3::Y, b - Vec3::Y, 2).fraction, 1.);
        assert_eq!(cast(a + Vec3::Y, b + Vec3::Y, 2).fraction, 1.);
        let c = vec3(2., 3., 0.);
        assert!((cast(c, c - Vec3::Y * 2., 2).fraction - 0.425).abs() < 0.0001);
        assert_eq!(cast(c - Vec3::Y, c, 2).fraction, 0.);
    }
    /// A head closer to a wall than the probe is wide: along the wall the path is free, through
    /// it is not. A body round the head is none.
    #[test]
    fn a_path_from_beside_a_wall_is_free_along_it_and_shut_through_it() {
        let mut scene = Spatial::default();
        scene.insert(2, wall());
        let head = vec3(1.9, 1.5, 0.);
        let cast = |reach: Vec3| {
            let near = CAMERA.near(&scene, 2, head, reach.xz(), |_| true);
            CAMERA.cast_near(&near, [head, head + reach], 0., &mut |_| Some(-1.)).unwrap()
        };
        assert_eq!(cast(Vec3::Z * 3.).fraction, 1.);
        assert_eq!(cast(-Vec3::X * 3.).fraction, 1.);
        let through = cast(Vec3::X * 3.);
        assert_eq!(through.cause, Some(Obstruction::Solid));
        assert!(through.fraction * 3. < 0.1, "{through:?}");
        let near = CAMERA.near(&scene, 2, vec3(2., 1.5, 0.), vec2(3., 0.), |_| true);
        assert!(near.is_empty(), "a body round the head shut it in");
    }
    #[test]
    fn slope_and_edge_of_stream_are_refined_before_the_wall() {
        let mut scene = Spatial::default();
        scene.insert(2, wall());
        let a = vec3(0., 1.5, 0.);
        let b = vec3(5., 1.5, 0.);
        let slope = CAMERA.cast(&scene, 2, a, b, |p| Some(p.x)).unwrap();
        assert_eq!(slope.cause, Some(Obstruction::Ground));
        assert!((slope.fraction * 5. - 1.27).abs() < 0.001);
        let edge = CAMERA
            .cast(&scene, 2, a, b, |p| (p.x < 1.1).then_some(0.))
            .unwrap();
        assert_eq!(edge.cause, Some(Obstruction::Unloaded));
        assert!((edge.fraction * 5. - 1.1).abs() < 0.001);
        assert!(CAMERA.cast(&scene, 2, a, b * 500., |_| Some(0.)).is_none());
    }
    #[test]
    fn rotated_wall_matches_dense_overlaps_around_an_orbit() {
        let mut scene = Spatial::default();
        let mut body = wall();
        body.footprint.axis = Vec2::from_angle(0.43);
        scene.insert(2, body);
        let a = Vec3::Y * 1.5;
        for i in 0..360 {
            let dir = Vec2::from_angle((i as f32).to_radians());
            let delta = vec3(dir.x, 0., dir.y) * 4.;
            let hit = CAMERA.cast(&scene, 2, a, a + delta, |_| Some(-1.)).unwrap();
            let shape = scene.iter(2).next().unwrap().footprint;
            let dense = (0..=4000)
                .map(|n| n as f32 / 4000.)
                .find(|&f| shape.touches(delta.xz() * f, CAMERA.radius))
                .unwrap_or(1.);
            assert!(
                (hit.fraction - dense).abs() <= 0.00026,
                "{i} {dense} {hit:?}"
            );
        }
    }
}
