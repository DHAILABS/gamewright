//! Slice 35: faces no view can see.
//!
//! A face is hidden when the space just in front of it is inside solid: points 1.5 mm in front of
//! the face (its centre and three points towards its corners, then a grid over it), cast towards
//! six directions, meet the back of a surface first every time. That catches faces buried inside other parts (a leg's
//! top inside a table top) and faces pressed flat against another part (a tile's underside on its
//! slab, a block's back against a wall's core). A face shared by copies is hidden only when it is
//! hidden in every copy. Glass, see-through, cut-out, card and cloth parts hide nothing, and
//! moving parts (skinned or morphing) are never judged.

use crate::atlas::CopyGroup;
use crate::deform::Bvh;
use crate::math::Vec3;
use crate::scene::{PartMesh, SceneMesh, Triangle};
use crate::texels_charts::HiddenFaces;

/// How far in front of a face the probe points sit.
const PROBE_OFFSET_M: f64 = 0.0015;
/// Spacing of the probe grid over a face the first probes find covered, and its most rows.
const GRID_SPACING_M: f64 = 0.02;
const GRID_MAX_ROWS: usize = 8;
/// How far in from a face's corners and edges the grid's outer points sit.
const GRID_EDGE_MARGIN_M: f64 = 0.003;
/// Copy groups larger than this are not judged (every copy would need its own probes).
const MAX_JUDGED_COPIES: usize = 64;
/// Cast directions: the six axes, tilted slightly so no ray runs along a wall's face.
const DIRS: [[f64; 3]; 6] = [
    [1.0, 0.0131, 0.0071],
    [-1.0, 0.0093, -0.0117],
    [0.0107, 1.0, 0.0153],
    [-0.0139, -1.0, 0.0089],
    [0.0079, -0.0127, 1.0],
    [-0.0113, 0.0101, -1.0],
];

fn occludes(pm: &PartMesh) -> bool {
    !(crate::transparent::part_is_transparent(pm)
        || crate::transparent::part_is_cutout(pm)
        || crate::cards::is_card_mesh(pm)
        || pm.soft_meta.as_ref().is_some_and(|sm| sm.kind == crate::settle::SoftKind::Cloth)
        || pm.triangles.len() < 4)
}

fn judged(pm: &PartMesh) -> bool {
    occludes(pm) && pm.skin_data.is_none() && pm.morph_targets.is_empty()
}

struct Solid {
    bvh: Bvh,
}

impl Solid {
    /// True when `p` is enclosed: in every direction, the first surface met faces away (a back
    /// face no farther than the nearest front face, so a tile resting on its slab, whose
    /// underside lies in the slab's top, still counts).
    fn enclosed(&self, p: Vec3, plane: (Vec3, f64)) -> bool {
        for d in DIRS {
            let dir = Vec3::new(d[0], d[1], d[2]).normalize();
            let Some(tb) = self.bvh.nearest_hit_facing(p, dir, true, plane) else { return false };
            if let Some(tf) = self.bvh.nearest_hit_facing(p, dir, false, plane) {
                if tf + 1e-4 < tb {
                    return false;
                }
            }
        }
        true
    }

    fn triangle_hidden(&self, tri: &Triangle) -> bool {
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        let n = e1.cross(e2);
        let len = n.length();
        if !(len > 1e-14) {
            return false;
        }
        let n = n.scale(1.0 / len);
        let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        let off = n.scale(PROBE_OFFSET_M);
        let plane = (n, tri.v[0].dot(n));
        if !self.enclosed(c.add(off), plane) {
            return false;
        }
        for v in tri.v {
            let p = c.add(v.sub(c).scale(0.7)).add(off);
            if !self.enclosed(p, plane) {
                return false;
            }
        }
        // A face the four probes find covered may still show through a gap (a mortar joint
        // between two bricks on it): probe a grid over it, a point every 2 cm or so (up to 8 rows),
        // corners and edge middles included, before calling it hidden.
        let longest = tri.v[0].sub(tri.v[1]).length().max(tri.v[1].sub(tri.v[2]).length()).max(tri.v[2].sub(tri.v[0]).length());
        let k = ((longest / GRID_SPACING_M).ceil() as usize).clamp(2, GRID_MAX_ROWS);
        for i in 0..=k {
            for j in 0..=(k - i) {
                let (a, b) = (i as f64 / k as f64, j as f64 / k as f64);
                let q = tri.v[0].scale(a).add(tri.v[1].scale(b)).add(tri.v[2].scale(1.0 - a - b));
                // Kept GRID_EDGE_MARGIN_M in from the face's rim (a knob flush on a valve's rim
                // covers it), and at least 4 % in.
                let d = q.sub(c).length();
                let s = if d > 1e-9 { ((d - GRID_EDGE_MARGIN_M) / d).clamp(0.0, 0.96) } else { 0.0 };
                let p = c.add(q.sub(c).scale(s)).add(off);
                if !self.enclosed(p, plane) {
                    return false;
                }
            }
        }
        true
    }
}

pub(crate) fn find_hidden_faces(scene: &SceneMesh, groups: &[CopyGroup]) -> HiddenFaces {
    let n_meshes = scene.meshes.len();
    let mut hidden: Vec<Vec<bool>> = vec![Vec::new(); n_meshes];
    let tris: Vec<Triangle> = scene
        .meshes
        .iter()
        .filter(|pm| occludes(pm))
        .flat_map(|pm| pm.triangles.iter().cloned())
        .collect();
    if tris.len() < 8 {
        return HiddenFaces { hidden };
    }
    let solid = Solid { bvh: Bvh::new(&tris) };

    // One job per copy group: the representative's triangles, judged in every member.
    let jobs: Vec<&CopyGroup> = groups
        .iter()
        .filter(|g| {
            g.members.len() <= MAX_JUDGED_COPIES
                && g.members.iter().all(|&m| judged(&scene.meshes[m]))
        })
        .collect();
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 8);
    let chunk = jobs.len().div_ceil(n_threads).max(1);
    let results: Vec<Vec<(usize, Vec<bool>)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .chunks(chunk)
            .map(|part| {
                let solid = &solid;
                scope.spawn(move || {
                    let mut out = Vec::with_capacity(part.len());
                    for g in part {
                        let rep = &scene.meshes[g.rep_mesh_idx];
                        let mut h = vec![false; rep.triangles.len()];
                        let mut any = false;
                        for (ti, slot) in h.iter_mut().enumerate() {
                            *slot = g.members.iter().all(|&m| {
                                scene.meshes[m].triangles.get(ti).is_some_and(|t| solid.triangle_hidden(t))
                            });
                            any |= *slot;
                        }
                        if any {
                            out.push((g.rep_mesh_idx, h));
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    for chunk in results {
        for (mi, h) in chunk {
            hidden[mi] = h;
        }
    }
    HiddenFaces { hidden }
}
