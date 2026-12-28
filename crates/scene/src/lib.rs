//! Upright shapes shared by a fixed-height walker and a 3D interaction ray.
//! Coordinates are metres, Y up. A positive yaw rotates +X toward +Z.
pub mod globe;
pub mod streaming;
pub mod agents;
pub mod graph;
pub mod composition;
pub mod world;
pub mod gameplay;
pub mod camera;
pub mod direction;
pub mod water;
pub mod gait;
pub mod character;
pub mod stance;
pub mod navigation;
pub mod navmesh;
pub mod route;
pub mod formation;
pub mod spatial;
pub mod triggers;
pub mod visibility;
mod floor;
mod walls;
mod sweep;
pub use sweep::{Contact, move_disk};
pub use walls::wall_section;
pub use floor::Floor;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub xz: Vec2,
    #[serde(default)]
    pub yaw_deg: f32,
}

impl Pose {
    pub fn axis(self) -> Vec2 {
        Vec2::from_angle(self.yaw_deg.to_radians())
    }
    pub fn point(self, local: Vec2) -> Vec2 {
        self.xz + self.axis().rotate(local)
    }
    pub fn child(self, local: Self) -> Self {
        Self {
            xz: self.point(local.xz),
            yaw_deg: self.yaw_deg + local.yaw_deg,
        }
    }
    pub fn vector3(self, v: Vec3) -> Vec3 {
        let p = self.axis().rotate(Vec2::new(v.x, v.z));
        Vec3::new(p.x, v.y, p.y)
    }
    pub fn point3(self, v: Vec3) -> Vec3 {
        self.vector3(v) + Vec3::new(self.xz.x, 0., self.xz.y)
    }
    pub fn rectangle(self, center: Vec2, size: Vec2) -> Rect {
        Rect {
            center: self.point(center),
            axis: self.axis(),
            half: size * 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub center: Vec2,
    pub axis: Vec2,
    pub half: Vec2,
}

impl Rect {
    fn local(self, delta: Vec2) -> Vec2 {
        Vec2::new(delta.dot(self.axis), delta.dot(self.axis.perp()))
    }
    pub fn touches(self, center: Vec2, radius: f32) -> bool {
        let outside = (self.local(center - self.center).abs() - self.half).max(Vec2::ZERO);
        outside.length_squared() < radius * radius
    }
    /// From a point to the nearest side, 0 inside.
    pub fn distance_to(self, p: Vec2) -> f32 {
        (self.local(p - self.center).abs() - self.half).max(Vec2::ZERO).length()
    }
    pub fn corners(self) -> [Vec2; 4] {
        let u = self.axis * self.half.x;
        let v = self.axis.perp() * self.half.y;
        [
            self.center + u + v,
            self.center + u - v,
            self.center - u + v,
            self.center - u - v,
        ]
    }
}

// A None target occludes interaction with everything behind it.
pub struct Body<T> {
    pub footprint: Rect,
    pub heights: [f32; 2],
    pub target: Option<T>,
}

#[derive(Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
    pub reach: f32,
}

impl Ray {
    fn distance<T>(self, body: &Body<T>) -> Option<f32> {
        let rect = body.footprint;
        let origin = rect.local(Vec2::new(self.origin.x, self.origin.z) - rect.center);
        let d = rect.local(Vec2::new(self.direction.x, self.direction.z));
        let mut near = 0f32;
        let mut far = self.reach;
        for (p, v, lo, hi) in [
            (origin.x, d.x, -rect.half.x, rect.half.x),
            (origin.y, d.y, -rect.half.y, rect.half.y),
            (
                self.origin.y,
                self.direction.y,
                body.heights[0],
                body.heights[1],
            ),
        ] {
            if v.abs() < 1e-6 {
                if p < lo || p > hi {
                    return None;
                }
            } else {
                let a = (lo - p) / v;
                let b = (hi - p) / v;
                near = near.max(a.min(b));
                far = far.min(a.max(b));
                if near > far {
                    return None;
                }
            }
        }
        Some(near)
    }

    pub fn pick<T>(self, bodies: impl IntoIterator<Item = Body<T>>) -> Option<T> {
        bodies
            .into_iter()
            .filter_map(|body| self.distance(&body).map(|t| (t, body.target)))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.is_some().cmp(&b.1.is_some())))
            .and_then(|(_, target)| target)
    }
}

/// Resolve short, fixed-step moves one axis at a time for wall sliding.
/// The caller limits translation to less than the walker's radius per step.
pub fn slide(position: &mut Vec2, delta: Vec2, free: impl Fn(Vec2) -> bool) -> bool {
    let mut blocked = false;
    for d in [Vec2::X * delta.x, Vec2::Y * delta.y] {
        if free(*position + d) {
            *position += d;
        } else {
            blocked = true;
        }
    }
    blocked
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_box_occludes_independent_of_iteration_order() {
        let pose = Pose {
            xz: Vec2::new(2., 1.),
            yaw_deg: 90.,
        };
        let body = |dz, target: Option<i32>| Body {
            footprint: pose.rectangle(Vec2::new(0., dz), Vec2::new(2., 0.2)),
            heights: [0., 2.],
            target,
        };
        let ray = Ray {
            origin: Vec3::new(0., 1., 1.),
            direction: Vec3::X,
            reach: 3.,
        };
        assert_eq!(ray.pick([body(0., Some(1)), body(1., None)]), None);
        assert_eq!(ray.pick([body(1., Some(2)), body(0., Some(1))]), Some(2));
        assert!(body(0., None).footprint.touches(Vec2::new(2.25, 1.8), 0.2));
        assert!(!body(0., None).footprint.touches(Vec2::new(2.4, 1.8), 0.2));
    }
    #[test]
    fn grazing_ray_checks_height_and_reach() {
        let b = || Body {
            footprint: Pose {
                xz: Vec2::ZERO,
                yaw_deg: 0.,
            }
            .rectangle(Vec2::ZERO, Vec2::ONE),
            heights: [0., 1.],
            target: Some("item"),
        };
        let ray = Ray {
            origin: Vec3::new(0., 1.5, 2.),
            direction: -Vec3::Z,
            reach: 3.,
        };
        assert_eq!(ray.pick([b()]), None);
        let down = Ray {
            direction: Vec3::new(0., -0.5, -1.).normalize(),
            ..ray
        };
        assert_eq!(down.pick([b()]), Some("item"));
        assert_eq!(Ray { reach: 1., ..down }.pick([b()]), None);
    }
}

pub mod district;
pub mod crowd;

pub mod hazard;
pub mod herd;
