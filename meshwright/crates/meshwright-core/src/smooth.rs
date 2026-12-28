use std::collections::HashMap;

use crate::math::Vec3;
use crate::scene::Triangle;

/// Compute smooth per-vertex normals split at creases exceeding `crease_deg` degrees.
///
/// Adjacent triangles sharing a vertex position (within ~1e-5 m) contribute their corner-angle
/// weighted face normal if and only if the dihedral angle between their face normals is strictly
/// less than `crease_deg` degrees. Faces meeting at >= `crease_deg` stay crisp/hard-edged.
pub fn compute_smooth_normals(triangles: &mut [Triangle], crease_deg: f64) {
    if triangles.is_empty() {
        return;
    }
    let crease = crease_deg.clamp(0.0, 180.0);
    if crease <= 1e-6 {
        for tri in triangles.iter_mut() {
            tri.v_normals = [tri.normal, tri.normal, tri.normal];
        }
        return;
    }

    let cos_threshold = crease.to_radians().cos();

    // Spatial hash of vertex positions -> list of (tri_idx, corner_angle_weight, face_normal)
    let quant = |v: Vec3| -> (i64, i64, i64) {
        (
            (v.x * 1e5).round() as i64,
            (v.y * 1e5).round() as i64,
            (v.z * 1e5).round() as i64,
        )
    };

    let mut buckets: HashMap<(i64, i64, i64), Vec<(usize, f64, Vec3)>> =
        HashMap::with_capacity(triangles.len());

    for (ti, tri) in triangles.iter().enumerate() {
        for ci in 0..3 {
            let v = tri.v[ci];
            let e1 = tri.v[(ci + 1) % 3].sub(v).normalize();
            let e2 = tri.v[(ci + 2) % 3].sub(v).normalize();
            let corner_angle = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
            buckets
                .entry(quant(v))
                .or_default()
                .push((ti, corner_angle, tri.normal));
        }
    }

    for (ti, tri) in triangles.iter_mut().enumerate() {
        let base_n = tri.normal;
        for ci in 0..3 {
            let key = quant(tri.v[ci]);
            let mut acc = Vec3::ZERO;
            if let Some(neighbors) = buckets.get(&key) {
                for &(other_ti, weight, other_n) in neighbors {
                    if other_ti == ti || base_n.dot(other_n) > cos_threshold {
                        acc = acc.add(other_n.scale(weight));
                    }
                }
            }
            let len = acc.length();
            tri.v_normals[ci] = if len > 1e-12 {
                acc.scale(1.0 / len)
            } else {
                base_n
            };
        }
    }
}

/// Measure the maximum smoothed dihedral angle (> 0) across shared edges of a smooth-shaded mesh.
/// Used as a secondary detector for `faceted_curve` when explicit curvature metadata isn't present.
pub fn max_smoothed_edge_turn_deg(triangles: &[Triangle], crease_deg: f64) -> f64 {
    let quant = |v: Vec3| -> (i64, i64, i64) {
        (
            (v.x * 1e5).round() as i64,
            (v.y * 1e5).round() as i64,
            (v.z * 1e5).round() as i64,
        )
    };
    let mut edge_faces: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<Vec3>> = HashMap::new();
    for tri in triangles {
        let qs = [quant(tri.v[0]), quant(tri.v[1]), quant(tri.v[2])];
        for i in 0..3 {
            let a = qs[i];
            let b = qs[(i + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(tri.normal);
        }
    }
    let mut max_deg = 0.0_f64;
    for normals in edge_faces.values() {
        if normals.len() == 2 {
            let deg = normals[0].dot(normals[1]).clamp(-1.0, 1.0).acos().to_degrees();
            if deg < crease_deg && deg > max_deg {
                max_deg = deg;
            }
        }
    }
    max_deg
}
