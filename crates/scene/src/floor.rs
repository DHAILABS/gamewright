//! Walkable triangle tops from an imported, Y-up model. The caller selects the
//! local height band so ceilings and furniture do not become walking surfaces.
use glam::{Vec2, Vec3};

#[derive(Default)]
pub struct Floor {
    faces: Vec<Face>,
}
struct Face {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
    min: Vec2,
    max: Vec2,
    area: f32,
}
fn xz(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}
impl Floor {
    pub fn from_triangles(
        triangles: impl IntoIterator<Item = [Vec3; 3]>,
        band: std::ops::RangeInclusive<f32>,
    ) -> Self {
        Self::surfaces(triangles, band, 0.8)
    }
    /// Include pitched roof faces but skip near-vertical wall sections.
    pub fn roof(
        triangles: impl IntoIterator<Item = [Vec3; 3]>,
        band: std::ops::RangeInclusive<f32>,
    ) -> Self {
        Self::surfaces(triangles, band, 0.2)
    }
    fn surfaces(
        triangles: impl IntoIterator<Item = [Vec3; 3]>,
        band: std::ops::RangeInclusive<f32>,
        min_up: f32,
    ) -> Self {
        let mut faces = vec![];
        for [a, b, c] in triangles {
            if ![a, b, c]
                .iter()
                .all(|p| p.is_finite() && band.contains(&p.y))
            {
                continue;
            }
            let (u, v) = (b - a, c - a);
            let normal = u.cross(v);
            if normal.length_squared() < 1e-12 || normal.y.abs() < normal.length() * min_up {
                continue;
            }
            faces.push(Face {
                origin: a,
                u,
                v,
                min: xz(a.min(b).min(c)),
                max: xz(a.max(b).max(c)),
                area: xz(u).perp_dot(xz(v)),
            })
        }
        Self { faces }
    }
    pub fn height(&self, p: Vec2) -> Option<f32> {
        self.heights(p).max_by(f32::total_cmp)
    }
    pub fn ceiling(&self, p: Vec2, above: f32) -> Option<f32> {
        self.heights(p)
            .filter(|v| *v > above)
            .min_by(f32::total_cmp)
    }
    fn heights(&self, p: Vec2) -> impl Iterator<Item = f32> + '_ {
        self.faces.iter().filter_map(move |f| {
            if !p.cmpge(f.min).all() || !p.cmple(f.max).all() {
                return None;
            }
            let d = p - xz(f.origin);
            let u = d.perp_dot(xz(f.v)) / f.area;
            let v = xz(f.u).perp_dot(d) / f.area;
            (u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001)
                .then_some(f.origin.y + f.u.y * u + f.v.y * v)
        })
    }
}
#[test]
fn supports_both_windings_and_ignores_walls_ceilings_and_gaps() {
    let a = [Vec3::ZERO, Vec3::X, Vec3::Z + Vec3::Y * 0.2];
    let b = [a[2], a[1], a[0]].map(|v| v + Vec3::Y * 0.5);
    let f = Floor::from_triangles(
        [
            a,
            b,
            [Vec3::ZERO, Vec3::X, Vec3::Y],
            a.map(|v| v + Vec3::Y * 3.),
        ],
        0.0..=1.,
    );
    assert!((f.height(Vec2::new(0.5, 0.5)).unwrap() - 0.6).abs() < 1e-5);
    assert!(f.height(Vec2::splat(0.75)).is_none());
}

#[test]
fn lowest_roof_above_floor_includes_pitch() {
    let pitched = [Vec3::ZERO, Vec3::X + Vec3::Y, Vec3::Z];
    let roof = Floor::roof(
        [1., 2., 4.].map(|y| pitched.map(|p| p + y * Vec3::Y)),
        0.0..=5.,
    );
    assert_eq!(roof.ceiling(Vec2::splat(0.25), 1.4), Some(2.25));
    assert_eq!(roof.ceiling(Vec2::splat(0.25), 2.25), Some(4.25));
    assert_eq!(roof.ceiling(Vec2::ONE, 0.), None);
}
