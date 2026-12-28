//! Analytic world-space poses for planted feet, elbow poles and prop sockets.
//! Inputs and outputs are metres. Solving never scales either bone.
use glam::{Affine3A, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct Chain {
    pub bend: Vec3,
    pub end: Vec3,
}
/// Reach toward a grip or ankle, clamping unreachable targets to the limb's
/// range. The pole is a world point on the desired side of the bend.
pub fn reach(root: Vec3, goal: Vec3, pole: Vec3, lengths: [f32; 2]) -> Option<Chain> {
    let [a, b] = lengths;
    if !(a > 0. && b > 0. && (a + b).is_finite() && pole.is_finite()) {
        return None;
    }
    let delta = goal - root;
    let dir = delta.try_normalize()?;
    let d = delta.length().clamp((a - b).abs(), a + b);
    let along = ((a - b) * (a + b) / d + d) * 0.5;
    let side = (pole - root)
        .reject_from_normalized(dir)
        .try_normalize()
        .unwrap_or_else(|| dir.any_orthonormal_vector());
    let bend = root + dir * along + side * (a * a - along * along).max(0.).sqrt();
    let end = root + dir * d;
    (bend.is_finite() && end.is_finite()).then_some(Chain { bend, end })
}

/// Sample the exact surface used by the game and return an upright contact
/// frame. Local +Z follows travel projected into the tangent plane.
pub fn contact(
    point: Vec3,
    facing: Vec3,
    spacing: f32,
    floor: impl Fn(f32, f32) -> f32,
) -> Option<Affine3A> {
    if !(spacing.is_finite() && spacing > 0.) {
        return None;
    }
    let (x, z) = (point.x, point.z);
    let p = Vec3::new(x, floor(x, z), z);
    let y = Vec3::new(
        floor(x - spacing, z) - floor(x + spacing, z),
        2. * spacing,
        floor(x, z - spacing) - floor(x, z + spacing),
    )
    .try_normalize()?;
    let right = y.cross(facing).try_normalize()?;
    p.is_finite()
        .then(|| Affine3A::from_cols(right.into(), y.into(), right.cross(y).into(), p.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clamp_without_stretch() {
        for d in [0.01, 0.4, 1., 20.] {
            let chain = reach(Vec3::ZERO, Vec3::Y * d, Vec3::X, [0.5, 0.4]).unwrap();
            assert!((chain.bend.length() - 0.5).abs() < 1e-5);
            assert!((chain.bend.distance(chain.end) - 0.4).abs() < 1e-5);
            assert!((chain.end.y - d.clamp(0.1, 0.9)).abs() < 1e-5);
            assert!(chain.bend.x >= 0.);
        }
        assert!(reach(Vec3::ZERO, Vec3::ZERO, Vec3::Y, [1., 1.]).is_none());
    }
    #[test]
    fn boot_meets_slope() {
        let f = contact(Vec3::X, Vec3::Z, 0.1, |x, z| x * 0.2 - z * 0.4).unwrap();
        let n = Vec3::new(-0.2, 1., 0.4).normalize();
        assert!((f.transform_vector3(Vec3::Y) - n).length() < 1e-5);
        assert_eq!(f.transform_point3(Vec3::ZERO).y, 0.2);
        assert!(contact(Vec3::ZERO, Vec3::X, 0., |_, _| 0.).is_none());
    }
}
