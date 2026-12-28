//! Slice 23c: the `"foot"` anchor for `place` and `at`.
//!
//! `place("bottom", at=...)` puts the middle of the bounding box's bottom face at the point. A
//! leaning trunk's foot is not there: the film's leaning pines stood up to a metre from the point
//! asked and floated on a slope. `"foot"` is the middle of a shape's lowest corners (those within
//! 2% of its height, at least 5 mm, of its lowest point), at that lowest height.

use crate::math::Vec3;
use crate::scene::SceneNode;

/// Share of the height (and least band in metres) counted as the foot.
pub const FOOT_SHARE: f64 = 0.02;
pub const FOOT_MIN_M: f64 = 0.005;

/// The foot of the parts under `nodes`, or `None` when they have no triangles.
pub fn foot_of(nodes: &[SceneNode]) -> Option<Vec3> {
    let mut parts = Vec::new();
    crate::terrain::collect_parts(nodes, &mut parts);
    let mut pts: Vec<Vec3> = Vec::new();
    for p in parts {
        let mesh = p.build_mesh(p.name.clone().unwrap_or_default(), String::new());
        for t in &mesh.triangles {
            pts.extend_from_slice(&t.v);
        }
    }
    foot_of_points(&pts)
}

/// The foot of a cloud of corners.
pub fn foot_of_points(pts: &[Vec3]) -> Option<Vec3> {
    let lo = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let hi = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    if !lo.is_finite() {
        return None;
    }
    let band = lo + (FOOT_SHARE * (hi - lo)).max(FOOT_MIN_M);
    // Each distinct corner once, so finely cut places do not pull the middle their way.
    let mut seen = std::collections::HashSet::new();
    let (mut sx, mut sz, mut n) = (0.0, 0.0, 0usize);
    for p in pts.iter().filter(|p| p.y <= band) {
        let k = ((p.x * 1e6).round() as i64, (p.y * 1e6).round() as i64, (p.z * 1e6).round() as i64);
        if seen.insert(k) {
            sx += p.x;
            sz += p.z;
            n += 1;
        }
    }
    Some(Vec3::new(sx / n as f64, lo, sz / n as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foot_of_a_leaning_post_is_under_its_low_end() {
        // A post from (0, 0, 0) leaning to (1, 3, 0): its box's bottom middle is at x = 0.5.
        let pts = [Vec3::new(-0.05, 0.0, -0.05), Vec3::new(0.05, 0.0, 0.05), Vec3::new(0.95, 3.0, 0.0), Vec3::new(1.05, 3.0, 0.0)];
        let f = foot_of_points(&pts).unwrap();
        assert!(f.x.abs() < 1e-9 && f.y == 0.0, "{f:?}");
    }
}
