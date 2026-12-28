//! Slice 23b: `sunk_too_deep` measured from the ground under a part.
//!
//! The check measured every part from `y = 0`. A stepping stone set on a stream bed with
//! `ground.height_at(x, z)`, or a post planted in a hillside, was then "sunk" by however far the
//! ground there lies below `y = 0`... or passed when the ground rises above it. When the asset has
//! terrain (`mw.terrain`, cliffs), a part over it is measured from the terrain's top surface under
//! its footprint: the lowest of nine points (corners, edge middles and centre of its box, just
//! inside), so a part on a slope may sink into the uphill side. Parts beside the terrain, and the
//! terrain itself, are measured from `y = 0` as before.

use crate::scene::{PartKind, PartMesh, SceneMesh, Triangle};

/// Height of a triangle's plane at `(x, z)` when the point lies inside its XZ projection.
fn tri_height_at(t: &Triangle, x: f64, z: f64) -> Option<f64> {
    let [a, b, c] = t.v;
    let d = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
    if d.abs() < 1e-14 {
        return None;
    }
    let l1 = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / d;
    let l2 = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / d;
    let l3 = 1.0 - l1 - l2;
    let e = -1e-9;
    if l1 < e || l2 < e || l3 < e {
        return None;
    }
    Some(l1 * a.y + l2 * b.y + l3 * c.y)
}

/// The meshes that are ground (terrain tiles and cliffs).
pub fn terrain_meshes(scene: &SceneMesh) -> Vec<&PartMesh> {
    scene.meshes.iter().filter(|m| matches!(m.part_kind, PartKind::Terrain { .. })).collect()
}

/// The terrain's top surface at `(x, z)`, if any terrain covers it.
fn top_at(terrain: &[&PartMesh], x: f64, z: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for m in terrain {
        if x < m.bounds.min.x - 1e-9 || x > m.bounds.max.x + 1e-9 || z < m.bounds.min.z - 1e-9 || z > m.bounds.max.z + 1e-9 {
            continue;
        }
        for t in &m.triangles {
            if t.normal.y <= 0.05 {
                continue; // sides and the slab's bottom
            }
            if let Some(y) = tri_height_at(t, x, z) {
                best = Some(best.map_or(y, |b: f64| b.max(y)));
            }
        }
    }
    best
}

/// The ground level `mesh` is measured from: the lowest terrain top under its footprint, or
/// `None` (measure from `y = 0`) for terrain itself and for parts beside the terrain.
pub fn ground_under(terrain: &[&PartMesh], mesh: &PartMesh) -> Option<f64> {
    if terrain.is_empty() || matches!(mesh.part_kind, PartKind::Terrain { .. }) {
        return None;
    }
    let b = &mesh.bounds;
    let inset = |lo: f64, hi: f64| {
        let m = (hi - lo) * 0.05;
        [lo + m, (lo + hi) * 0.5, hi - m]
    };
    let mut lowest: Option<f64> = None;
    for x in inset(b.min.x, b.max.x) {
        for z in inset(b.min.z, b.max.z) {
            if let Some(y) = top_at(terrain, x, z) {
                lowest = Some(lowest.map_or(y, |l: f64| l.min(y)));
            }
        }
    }
    lowest
}
