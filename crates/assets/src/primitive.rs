//! Small unindexed primitives for blockouts, debug views and fallback meshes.
mod shapes;
pub use shapes::Shapes;
use glam::Vec3;

/// Triangle list with outward winding and linear vertex colour.
pub fn cuboid(center: Vec3, size: Vec3, color: Vec3) -> Vec<[f32; 6]> {
    if !center.is_finite() || !size.is_finite() || !color.is_finite() || size.min_element() <= 0. {
        return vec![];
    }
    let mut out = Vec::with_capacity(36);
    let half = size * 0.5;
    for (normal, u, v) in [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::Z, Vec3::X, Vec3::Y),
    ] {
        for sign in [-1., 1.] {
            for (x, y) in [
                (-1., -1.),
                (1., -1.),
                (1., 1.),
                (-1., -1.),
                (1., 1.),
                (-1., 1.),
            ] {
                let p = center + half * (sign * normal + u * (x * sign) + v * y);
                out.push([p.x, p.y, p.z, color.x, color.y, color.z])
            }
        }
    }
    out
}
#[test]
fn faces_point_out_and_cover_extents() {
    let center = Vec3::new(2., 3., -4.);
    let half = Vec3::new(0.5, 1., 1.5);
    let mesh = cuboid(center, 2. * half, Vec3::ONE);
    assert_eq!(mesh.len(), 36);
    for tri in mesh.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|v| Vec3::from_slice(&v) - center);
        assert_eq!(a.abs(), half);
        assert!((b - a).cross(c - a).dot(a) > 0.);
    }
    assert!(cuboid(center, Vec3::ZERO, Vec3::ONE).is_empty());
}
