//! Camera transforms and projected Gaussian geometry shared by native and browser games.
use glam::{Mat4, Quat, Vec2, Vec3, Vec4, vec2};
pub mod splat;
pub mod cinema;

/// A disk in local XY with +Z pointing along traversal. Use equal frame
/// orientations for a straight passage, or rotate the exit for a corner.
#[derive(Debug, Clone, Copy)]
pub struct Portal {
    pub entry: Mat4,
    pub exit: Mat4,
    pub radius: f32,
}
impl Portal {
    pub fn new(a: Vec3, qa: Quat, b: Vec3, qb: Quat, radius: f32) -> Option<Self> {
        if !(a.is_finite()
            && b.is_finite()
            && qa.is_normalized()
            && qb.is_normalized()
            && radius.is_finite()
            && radius > 0.)
        {
            return None;
        }
        Some(Self {
            entry: Mat4::from_rotation_translation(qa, a),
            exit: Mat4::from_rotation_translation(qb, b),
            radius,
        })
    }
    pub fn map(self) -> Mat4 {
        self.exit * self.entry.inverse()
    }
    pub fn reverse(self) -> Self {
        Self {
            entry: self.exit,
            exit: self.entry,
            ..self
        }
    }
    /// Preserve screen coordinates and parallax for arbitrary perspective or off-axis projections.
    pub fn view_projection(self, vp: Mat4) -> Mat4 {
        vp * self.reverse().map()
    }
    /// World-space half-space retained when viewing the exit. Dot with homogeneous position.
    pub fn clip_plane(self) -> Vec4 {
        let n = self.exit.z_axis.truncate();
        n.extend(-n.dot(self.exit.w_axis.truncate()))
    }
    /// Sweep the segment, including high-speed crossings, against the inset disk.
    pub fn crossed(self, start: Vec3, end: Vec3, margin: f32) -> bool {
        let inv = self.entry.inverse();
        let a = inv.transform_point3(start);
        let b = inv.transform_point3(end);
        if a.z >= 0. || b.z < 0. || !(0. ..self.radius).contains(&margin) {
            return false;
        }
        a.lerp(b, -a.z / (b.z - a.z)).truncate().length_squared() <= (self.radius - margin).powi(2)
    }
}

/// The rotation of a portal frame that stands upright: +Z along `toward` over the ground, +Y up.
/// None when `toward` points straight up or down.
pub fn upright(toward: Vec3) -> Option<Quat> {
    let flat = vec2(toward.x, toward.z).try_normalize()?;
    Some(Quat::from_rotation_y(flat.x.atan2(flat.y)))
}

/// The clear shape of a portal in the XY plane of its frame: a rectangle with round corners. With a
/// corner as large as both halves it is a disk, with none a gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    pub half: Vec2,
    /// Its middle in the frame. A frame that stands on the floor has the middle above it.
    pub middle: Vec2,
    pub corner: f32,
}
impl Opening {
    pub fn disk(middle: Vec2, radius: f32) -> Self {
        Self { half: Vec2::splat(radius), middle, corner: radius }
    }
    /// Metres from the edge, negative inside.
    pub fn distance(self, p: Vec2) -> f32 {
        let corner = self.corner.clamp(0., self.half.min_element());
        let q = (p - self.middle).abs() - self.half + corner;
        q.max(Vec2::ZERO).length() + q.max_element().min(0.) - corner
    }
    /// The point of the edge in this direction from the middle.
    pub fn edge(self, angle: f32) -> Vec2 {
        let dir = Vec2::from_angle(angle);
        let (mut near, mut far) = (0., self.half.length() + 1.);
        for _ in 0..32 {
            let at = (near + far) * 0.5;
            if self.distance(self.middle + dir * at) < 0. { near = at } else { far = at }
        }
        self.middle + dir * near
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_exit_preserves_pixels_and_clips() {
        let p = Portal::new(
            Vec3::Z * 3.,
            Quat::IDENTITY,
            Vec3::X * 14.,
            Quat::from_rotation_y(1.1),
            1.5,
        )
        .unwrap();
        let m = Mat4::perspective_lh(1., 1.6, 0.1, 100.)
            * Mat4::look_at_lh(Vec3::X, Vec3::Z * 6., Vec3::Y);
        for v in [Vec3::Z * 4., Vec3::new(-2., 1., 7.)] {
            let x = p.map().transform_point3(v);
            assert!(
                m.project_point3(v)
                    .distance(p.view_projection(m).project_point3(x))
                    < 1e-5
            );
            assert!(p.clip_plane().dot(x.extend(1.)) > 0.);
            assert!(p.reverse().map().transform_point3(x).distance(v) < 1e-5);
        }
        assert!(p.crossed(Vec3::ZERO, Vec3::Z * 9., 0.1));
        assert!(!p.crossed(Vec3::X * 2., Vec3::X * 2. + Vec3::Z * 9., 0.));
        assert!(!p.crossed(Vec3::Z * 8., Vec3::ZERO, 0.));
    }
}
