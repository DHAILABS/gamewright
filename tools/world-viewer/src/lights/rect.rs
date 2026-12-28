use glam::{Vec2, Vec3};

/// A luminous rectangle in world metres. Position is its centre, normal faces
/// the lit side and up sets the height axis. Color is linear emitted radiance.
/// Doubling the area doubles distant illumination at the same radiance.
/// Range fades smoothly with distance to the nearest point on the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectLight {
    pub position: Vec3,
    pub normal: Vec3,
    pub up: Vec3,
    /// Full width and height.
    pub size: Vec2,
    pub range: f32,
    pub color: Vec3,
    pub two_sided: bool,
    pub shadow: bool,
}

impl RectLight {
    /// The axes need not be unit length. An invalid panel, including one with
    /// parallel axes, is ignored by the renderer.
    pub fn new(
        position: Vec3,
        normal: Vec3,
        up: Vec3,
        size: Vec2,
        range: f32,
        color: Vec3,
    ) -> Self {
        Self {
            position,
            normal,
            up,
            size,
            range,
            color,
            two_sided: false,
            shadow: false,
        }
    }

    /// Emit the same radiance from both sides.
    pub fn two_sided(mut self) -> Self {
        self.two_sided = true;
        self
    }

    /// Approximate occlusion with one shadow cube at the centre. Shares the
    /// two local shadow slots with point and spot lights.
    pub fn shadowed(mut self) -> Self {
        self.shadow = true;
        self
    }

    pub fn valid(&self) -> bool {
        self.position.is_finite()
            && self.color.is_finite()
            && self.color.min_element() >= 0.
            && self.size.is_finite()
            && self.size.min_element() > 0.
            && self.range > 0.
            && self.reach().is_finite()
            && self.axes().is_some()
    }

    fn axes(&self) -> Option<[Vec3; 3]> {
        let normal = self.normal.try_normalize()?;
        let right = self.up.try_normalize()?.cross(normal);
        if right.length_squared() < 1e-10 {
            return None;
        }
        let right = right.try_normalize()?;
        Some([right, normal.cross(right), normal])
    }

    // Conservative radius for grid membership, shadow projection and casters.
    fn reach(&self) -> f32 {
        self.range + 0.5 * self.size.length()
    }

    pub(super) fn distance(&self, focus: Vec3) -> Option<f32> {
        if !self.valid() || self.color.max_element() == 0. {
            return None;
        }
        let [x, y, n] = self.axes()?;
        let p = focus - self.position;
        let gap = (Vec2::new(p.dot(x), p.dot(y)).abs() - 0.5 * self.size).max(Vec2::ZERO);
        Some(gap.extend(p.dot(n)).length())
    }

    pub(super) fn write(&self, light: &mut [f32], shape: &mut [f32]) {
        let [x, y, n] = self.axes().expect("validated panel");
        // -3 in aim.w distinguishes panels from points (-2) and cones.
        // The sign of color.w encodes sidedness, its magnitude the fade range.
        let signed = if self.two_sided {
            -self.range
        } else {
            self.range
        };
        light[..4].copy_from_slice(&self.position.extend(self.reach()).to_array());
        light[4..8].copy_from_slice(&self.color.extend(signed).to_array());
        light[8..12].copy_from_slice(&n.extend(-3.).to_array());
        shape[..4].copy_from_slice(&x.extend(self.size.x * 0.5).to_array());
        shape[4..8].copy_from_slice(&y.extend(self.size.y * 0.5).to_array());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::{GRID, Light, MAX, RECT_FLOATS, casting, cells, pack_scene};

    fn ceiling() -> RectLight {
        RectLight::new(
            Vec3::Y,
            Vec3::NEG_Y * 2.,
            Vec3::Z + Vec3::Y,
            Vec2::new(20., 4.),
            2.,
            Vec3::ONE,
        )
    }

    #[test]
    fn a_near_edge_outranks_a_near_point_and_uses_one_slot() {
        let p = ceiling().two_sided().shadowed();
        let points = vec![Light::point(Vec3::new(9., 1.5, 0.), 1., Vec3::ONE).shadowed(); MAX];
        let mut shapes = [0.; RECT_FLOATS];
        let (block, dropped) = pack_scene(&points, &[p], Vec3::X * 9., &mut shapes);
        assert_eq!(dropped, 1);
        assert_eq!(block[0], MAX as f32);
        assert_eq!(block[11], -2.);
        assert_eq!(block[15], -3.);
        assert!(Vec3::from_slice(&shapes).abs_diff_eq(Vec3::X, 1e-6));
        assert!(Vec3::from_slice(&shapes[4..]).abs_diff_eq(Vec3::Z, 1e-6));
        assert_eq!([shapes[3], shapes[7]], [10., 2.]);
        assert_eq!(
            casting(&block),
            [
                Some((p.position, p.reach())),
                Some((points[0].position, 1.))
            ]
        );
    }

    #[test]
    fn grid_keeps_edges_even_across_the_outer_boundary() {
        let mut p = ceiling();
        p.position.x = 120.;
        let (block, _) = pack_scene(&[], &[p], Vec3::ZERO, &mut [0.; RECT_FLOATS]);
        let grid = cells(&block, Vec3::ZERO, false);
        assert_eq!(grid.outside[0], 1);
        let wide = cells(&block, Vec3::ZERO, true);
        assert_eq!((wide.outside[0], wide.masks[GRID * (GRID + 32) + 35][0]), (0, 1));
        // The west edge at x=110 is well beyond the fade range from the centre.
        assert_eq!(grid.masks[GRID * 32 + 59][0], 1);
        assert_eq!(grid.masks[GRID * 32 + 55][0], 0);
    }

    #[test]
    fn malformed_panels_never_consume_light_or_shadow_slots() {
        let p = ceiling().shadowed();
        for bad in [
            RectLight { size: Vec2::X, ..p },
            RectLight {
                size: Vec2::splat(f32::MAX),
                ..p
            },
            RectLight {
                color: Vec3::NEG_X,
                ..p
            },
            RectLight {
                normal: Vec3::NAN,
                ..p
            },
            RectLight { up: Vec3::Y, ..p },
            RectLight { range: 0., ..p },
            RectLight {
                position: Vec3::INFINITY,
                ..p
            },
        ] {
            assert!(!bad.valid());
            let (block, dropped) = pack_scene(&[], &[bad], Vec3::ZERO, &mut [0.; RECT_FLOATS]);
            assert_eq!((block[0], dropped, casting(&block)), (0., 0, [None, None]));
        }
    }
}
