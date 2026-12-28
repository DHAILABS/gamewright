use std::collections::HashMap;

use crate::math::Vec3;
use crate::scene::{PartMesh, SceneMesh};
use crate::toon::ToonConfig;

/// Per-part outline override set by `shape.outline(width)` or `shape.outline(None)`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum OutlineOverride {
    /// Inherit the asset's `ToonConfig::outline` width.
    #[default]
    Inherit,
    /// Explicitly disable outlines on this part (`shape.outline(None)` or `0.0`).
    Off,
    /// Use an explicit outline thickness in metres (`> 0.0`).
    Width(f64),
}

impl OutlineOverride {
    pub fn resolve(self, default_width: f64) -> Option<f64> {
        match self {
            Self::Inherit => {
                if default_width > 0.0 {
                    Some(default_width)
                } else {
                    None
                }
            }
            Self::Off => None,
            Self::Width(w) => {
                if w > 0.0 {
                    Some(w)
                } else {
                    None
                }
            }
        }
    }
}

/// One triangle of an inverted-hull outline mesh (winding already flipped).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlineTriangle {
    /// Displaced world-space vertices in flipped winding order (`[v0, v2, v1]`).
    pub v: [Vec3; 3],
    /// Unit face normal pointing inward (consistent with flipped winding).
    pub normal: Vec3,
    /// Per-vertex normals pointing inward (flipped welded normals).
    pub v_normals: [Vec3; 3],
    /// Source world-scale UVs copied in flipped corner order (`[uv0, uv2, uv1]`) for cut-out masking.
    pub uv: [[f64; 2]; 3],
    /// Optional skinning joint indices copied from the source triangle in flipped corner order.
    pub joints: Option<[[u16; 4]; 3]>,
    /// Optional skinning joint weights copied from the source triangle in flipped corner order.
    pub weights: Option<[[f32; 4]; 3]>,
}

/// Inverted-hull outline mesh generated for a single `PartMesh`.
#[derive(Debug, Clone)]
pub struct OutlineMesh {
    pub part_idx: usize,
    pub part_name: String,
    pub width_m: f64,
    /// `triangles[..hull_triangles]` are the inverted hull; any after them are slice 11b contact
    /// lines along joints with other parts.
    pub hull_triangles: usize,
    pub triangles: Vec<OutlineTriangle>,
}

#[inline]
fn quantize_pos(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * 1e5).round() as i64,
        (v.y * 1e5).round() as i64,
        (v.z * 1e5).round() as i64,
    )
}

/// Build a closed inverted-hull outline mesh for `part_mesh`:
///
/// 1. Welds all vertices sharing a spatial position (1e-5 m tolerance), ignoring crease angles.
/// 2. Accumulates corner-angle-weighted face normals at every welded vertex so sharp corners
///    (such as a cube's 8 corners) move along one shared outward normal and never split apart.
/// 3. Pushes each vertex outward by `width_m` along its unit welded normal.
/// 4. Flips triangle winding (`[v0, v2, v1]`) and negates normals so ordinary back-face culling
///    renders only the silhouette shell in any glTF viewer or game engine.
pub fn build_outline_mesh(part_mesh: &PartMesh, part_idx: usize, width_m: f64) -> OutlineMesh {
    if part_mesh.triangles.is_empty() || width_m <= 0.0 {
        return OutlineMesh {
            part_idx,
            part_name: part_mesh.name.clone(),
            width_m,
            hull_triangles: 0,
            triangles: Vec::new(),
        };
    }

    if part_mesh.is_displaced {
        return build_displaced_outline_mesh(part_mesh, part_idx, width_m);
    }

    // Step 1 & 2: Weld vertex positions and accumulate corner-angle-weighted face normals.
    let mut normal_accum: HashMap<(i64, i64, i64), Vec3> =
        HashMap::with_capacity(part_mesh.triangles.len());
    for tri in &part_mesh.triangles {
        let fn_vec = tri.normal;
        if fn_vec.length_sq() < 1e-18 {
            continue;
        }
        for ci in 0..3 {
            let v = tri.v[ci];
            let e1 = tri.v[(ci + 1) % 3].sub(v);
            let e2 = tri.v[(ci + 2) % 3].sub(v);
            let l1 = e1.length();
            let l2 = e2.length();
            let corner_angle = if l1 > 1e-12 && l2 > 1e-12 {
                e1.scale(1.0 / l1)
                    .dot(e2.scale(1.0 / l2))
                    .clamp(-1.0, 1.0)
                    .acos()
                    .max(1e-4)
            } else {
                1e-4
            };
            let key = quantize_pos(v);
            let entry = normal_accum.entry(key).or_insert(Vec3::ZERO);
            *entry = entry.add(fn_vec.scale(corner_angle));
        }
    }

    // Normalize welded smooth normals once so identical positions produce bit-identical offsets.
    let mut welded_normals: HashMap<(i64, i64, i64), Vec3> =
        HashMap::with_capacity(normal_accum.len());
    for (key, acc) in normal_accum {
        let len = acc.length();
        if len > 1e-9 {
            welded_normals.insert(key, acc.scale(1.0 / len));
        }
    }

    // Step 3 & 4: Displace vertices along welded normals and flip triangle winding.
    let mut out_tris = Vec::with_capacity(part_mesh.triangles.len());
    let skin = part_mesh.skin_data.as_ref();

    for (ti, tri) in part_mesh.triangles.iter().enumerate() {
        let mut pushed = [Vec3::ZERO; 3];
        let mut wn = [Vec3::ZERO; 3];
        for ci in 0..3 {
            let key = quantize_pos(tri.v[ci]);
            let n = welded_normals
                .get(&key)
                .copied()
                .unwrap_or(tri.normal);
            wn[ci] = n;
            pushed[ci] = tri.v[ci].add(n.scale(width_m));
        }

        // Flip winding: [0, 2, 1]
        let fv = [pushed[0], pushed[2], pushed[1]];
        let raw_n = fv[1].sub(fv[0]).cross(fv[2].sub(fv[0]));
        let n_len = raw_n.length();
        let f_normal = if n_len > 1e-12 {
            raw_n.scale(1.0 / n_len)
        } else {
            tri.normal.scale(-1.0)
        };
        let f_vnormals = [wn[0].scale(-1.0), wn[2].scale(-1.0), wn[1].scale(-1.0)];

        let (joints, weights) = match skin {
            Some(sd) => {
                let tj = sd.tri_joints[ti];
                let tw = sd.tri_weights[ti];
                (Some([tj[0], tj[2], tj[1]]), Some([tw[0], tw[2], tw[1]]))
            }
            None => (None, None),
        };

        out_tris.push(OutlineTriangle {
            v: fv,
            normal: f_normal,
            v_normals: f_vnormals,
            uv: [tri.uv[0], tri.uv[2], tri.uv[1]],
            joints,
            weights,
        });
    }

    OutlineMesh {
        part_idx,
        part_name: part_mesh.name.clone(),
        width_m,
        hull_triangles: out_tris.len(),
        triangles: out_tris,
    }
}

/// Build a closed inverted-hull outline mesh for a noise-displaced part (`part_mesh.is_displaced`).
///
/// Noise displacement creates small concave grooves, dimples, and overhangs whose raw inverted-hull
/// triangles fold or face the camera as noisy black strokes across interior faces.
///
/// For compact, unskinned displaced masses (boulders, faceted slabs, chipped stone — where the
/// original volume is >= 78% of the 3D convex hull and no vertex sits deep inside the hull), we
/// build the inverted outline hull directly from the 3D convex envelope of the vertices. Every
/// dihedral angle is strictly convex, so outlines follow the outer facets cleanly with zero
/// crawling noise, zero self-intersections, and zero silhouette gaps.
///
/// For genuinely concave or skinned displaced shapes (e.g., displaced arches or rigged parts), we
/// preserve the source topology and apply outward-only inverse-distance-weighted Laplacian bridging
/// to lift recessed noise valleys without shrinking convex facet edges.
fn build_displaced_outline_mesh(part_mesh: &PartMesh, part_idx: usize, width_m: f64) -> OutlineMesh {
    let mut key_to_vid: HashMap<(i64, i64, i64), usize> =
        HashMap::with_capacity(part_mesh.triangles.len());
    let mut orig_pos: Vec<Vec3> = Vec::new();
    let mut tri_vids: Vec<[usize; 3]> = Vec::with_capacity(part_mesh.triangles.len());

    for tri in &part_mesh.triangles {
        let mut vids = [0_usize; 3];
        for ci in 0..3 {
            let key = quantize_pos(tri.v[ci]);
            let vid = *key_to_vid.entry(key).or_insert_with(|| {
                let id = orig_pos.len();
                orig_pos.push(tri.v[ci]);
                id
            });
            vids[ci] = vid;
        }
        tri_vids.push(vids);
    }

    // Try convex-envelope outline hull for compact, unskinned displaced shapes.
    if part_mesh.skin_data.is_none() && orig_pos.len() >= 4 {
        if let Some(convex_hull) =
            try_build_convex_displaced_outline(part_mesh, &orig_pos, &tri_vids, part_idx, width_m)
        {
            return convex_hull;
        }
    }

    let n_verts = orig_pos.len();
    let mut nbrs: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
    for &[a, b, c] in &tri_vids {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u != v {
                if !nbrs[u].contains(&v) {
                    nbrs[u].push(v);
                }
                if !nbrs[v].contains(&u) {
                    nbrs[v].push(u);
                }
            }
        }
    }

    // Helper: compute corner-angle-weighted welded outward normals from vertex positions.
    let compute_welded = |positions: &[Vec3], fallback: Option<&[Vec3]>| -> Vec<Vec3> {
        let mut acc = vec![Vec3::ZERO; n_verts];
        for (ti, &[i0, i1, i2]) in tri_vids.iter().enumerate() {
            let v0 = positions[i0];
            let v1 = positions[i1];
            let v2 = positions[i2];
            let raw = v1.sub(v0).cross(v2.sub(v0));
            let rlen = raw.length();
            let fn_vec = if rlen > 1e-12 {
                raw.scale(1.0 / rlen)
            } else {
                part_mesh.triangles[ti].normal
            };
            if fn_vec.length_sq() < 1e-18 {
                continue;
            }
            let vs = [v0, v1, v2];
            let ids = [i0, i1, i2];
            for ci in 0..3 {
                let e1 = vs[(ci + 1) % 3].sub(vs[ci]);
                let e2 = vs[(ci + 2) % 3].sub(vs[ci]);
                let l1 = e1.length();
                let l2 = e2.length();
                let ang = if l1 > 1e-12 && l2 > 1e-12 {
                    e1.scale(1.0 / l1)
                        .dot(e2.scale(1.0 / l2))
                        .clamp(-1.0, 1.0)
                        .acos()
                        .max(1e-4)
                } else {
                    1e-4
                };
                acc[ids[ci]] = acc[ids[ci]].add(fn_vec.scale(ang));
            }
        }
        let mut out = Vec::with_capacity(n_verts);
        for vid in 0..n_verts {
            let len = acc[vid].length();
            if len > 1e-9 {
                let n = acc[vid].scale(1.0 / len);
                if let Some(fb) = fallback {
                    if n.dot(fb[vid]) >= 0.0 {
                        out.push(n);
                    } else {
                        out.push(fb[vid]);
                    }
                } else {
                    out.push(n);
                }
            } else if let Some(fb) = fallback {
                out.push(fb[vid]);
            } else {
                out.push(Vec3::new(0.0, 1.0, 0.0));
            }
        }
        out
    };

    let base_wn = compute_welded(&orig_pos, None);

    // Outward-only inverse-distance-weighted Laplacian bridging: lifts concave displaced grooves,
    // strata shelves, and dimples flush with surrounding convex facets (weighting nearby crease
    // neighbours over distant facet corners) without ever pulling convex facet edges inward.
    let max_bridge = (width_m * 6.0).clamp(0.05, 0.12);
    let mut hull_pos = orig_pos.clone();
    let mut next_pos = hull_pos.clone();
    for _ in 0..24 {
        for vid in 0..n_verts {
            let ns = &nbrs[vid];
            if ns.is_empty() {
                next_pos[vid] = hull_pos[vid];
                continue;
            }
            let mut avg = Vec3::ZERO;
            let mut w_sum = 0.0_f64;
            for &nb in ns {
                let d = orig_pos[nb].sub(orig_pos[vid]).length().max(0.01);
                let w = 1.0 / d;
                avg = avg.add(hull_pos[nb].scale(w));
                w_sum += w;
            }
            avg = avg.scale(1.0 / w_sum.max(1e-12));
            let wn = base_wn[vid];
            let out_proj = avg.sub(hull_pos[vid]).dot(wn);
            if out_proj > 0.0 {
                let cur_out = hull_pos[vid].sub(orig_pos[vid]).dot(wn);
                let step = (out_proj * 0.65).min((max_bridge - cur_out).max(0.0));
                next_pos[vid] = hull_pos[vid].add(wn.scale(step));
            } else {
                next_pos[vid] = hull_pos[vid];
            }
        }
        std::mem::swap(&mut hull_pos, &mut next_pos);
    }

    let hull_wn = compute_welded(&hull_pos, Some(&base_wn));
    // Compute per-vertex miter compensation so acute faceted corners keep full `width_m`
    // perpendicular outline thickness instead of thinning below 1 pixel (`outline_gap`).
    let mut min_cos = vec![1.0_f64; n_verts];
    for &[i0, i1, i2] in &tri_vids {
        let raw = hull_pos[i1]
            .sub(hull_pos[i0])
            .cross(hull_pos[i2].sub(hull_pos[i0]));
        let rlen = raw.length();
        if rlen > 1e-12 {
            let fn_vec = raw.scale(1.0 / rlen);
            for &vid in &[i0, i1, i2] {
                let c = hull_wn[vid].dot(fn_vec);
                if c > 0.1 {
                    min_cos[vid] = min_cos[vid].min(c);
                }
            }
        }
    }

    let mut pushed_pos: Vec<Vec3> = Vec::with_capacity(n_verts);
    for vid in 0..n_verts {
        let miter = (1.0 / min_cos[vid].clamp(0.55, 1.0)).min(1.85);
        pushed_pos.push(hull_pos[vid].add(hull_wn[vid].scale(width_m * miter)));
    }

    let mut out_tris = Vec::with_capacity(part_mesh.triangles.len());
    let skin = part_mesh.skin_data.as_ref();
    for (ti, tri) in part_mesh.triangles.iter().enumerate() {
        let [i0, i1, i2] = tri_vids[ti];
        let fv = [pushed_pos[i0], pushed_pos[i2], pushed_pos[i1]];
        let raw_n = fv[1].sub(fv[0]).cross(fv[2].sub(fv[0]));
        let n_len = raw_n.length();
        let f_normal = if n_len > 1e-12 {
            raw_n.scale(1.0 / n_len)
        } else {
            tri.normal.scale(-1.0)
        };
        let f_vnormals = [
            hull_wn[i0].scale(-1.0),
            hull_wn[i2].scale(-1.0),
            hull_wn[i1].scale(-1.0),
        ];

        let (joints, weights) = match skin {
            Some(sd) => {
                let tj = sd.tri_joints[ti];
                let tw = sd.tri_weights[ti];
                (Some([tj[0], tj[2], tj[1]]), Some([tw[0], tw[2], tw[1]]))
            }
            None => (None, None),
        };

        out_tris.push(OutlineTriangle {
            v: fv,
            normal: f_normal,
            v_normals: f_vnormals,
            uv: [tri.uv[0], tri.uv[2], tri.uv[1]],
            joints,
            weights,
        });
    }

    OutlineMesh {
        part_idx,
        part_name: part_mesh.name.clone(),
        width_m,
        hull_triangles: out_tris.len(),
        triangles: out_tris,
    }
}

fn signed_mesh_volume(pos: &[Vec3], tris: &[[usize; 3]]) -> f64 {
    let mut sum = 0.0_f64;
    for &[a, b, c] in tris {
        sum += pos[a].dot(pos[b].cross(pos[c]));
    }
    sum / 6.0
}

#[derive(Clone, Copy)]
struct HullFace {
    v: [usize; 3],
    normal: Vec3,
}

fn make_hull_face(pos: &[Vec3], a: usize, b: usize, c: usize, interior: Vec3) -> Option<HullFace> {
    let pa = pos[a];
    let pb = pos[b];
    let pc = pos[c];
    let raw = pb.sub(pa).cross(pc.sub(pa));
    let len = raw.length();
    if len <= 1e-12 {
        return None;
    }
    let mut n = raw.scale(1.0 / len);
    let mut v = [a, b, c];
    if n.dot(pa.sub(interior)) < 0.0 {
        v.swap(1, 2);
        n = n.scale(-1.0);
    }
    Some(HullFace { v, normal: n })
}

fn try_build_convex_displaced_outline(
    part_mesh: &PartMesh,
    orig_pos: &[Vec3],
    tri_vids: &[[usize; 3]],
    part_idx: usize,
    width_m: f64,
) -> Option<OutlineMesh> {
    let n = orig_pos.len();
    if n < 4 {
        return None;
    }

    let mut bmin = orig_pos[0];
    let mut bmax = orig_pos[0];
    for &p in orig_pos {
        bmin.x = bmin.x.min(p.x);
        bmin.y = bmin.y.min(p.y);
        bmin.z = bmin.z.min(p.z);
        bmax.x = bmax.x.max(p.x);
        bmax.y = bmax.y.max(p.y);
        bmax.z = bmax.z.max(p.z);
    }
    let diag = bmax.sub(bmin).length();
    if diag <= 1e-6 {
        return None;
    }

    // 1. Pick 4 well-separated non-coplanar vertices for the seed tetrahedron.
    let mut i0 = 0_usize;
    for i in 1..n {
        if orig_pos[i].x < orig_pos[i0].x
            || (orig_pos[i].x == orig_pos[i0].x && orig_pos[i].y < orig_pos[i0].y)
        {
            i0 = i;
        }
    }
    let mut i1 = i0;
    let mut best_d2 = -1.0_f64;
    for i in 0..n {
        let d2 = orig_pos[i].sub(orig_pos[i0]).length_sq();
        if d2 > best_d2 {
            best_d2 = d2;
            i1 = i;
        }
    }
    if best_d2 <= (1e-5 * diag).powi(2) {
        return None;
    }
    let e01 = orig_pos[i1].sub(orig_pos[i0]);
    let mut i2 = i0;
    let mut best_area2 = -1.0_f64;
    for i in 0..n {
        if i == i0 || i == i1 {
            continue;
        }
        let a2 = e01.cross(orig_pos[i].sub(orig_pos[i0])).length_sq();
        if a2 > best_area2 {
            best_area2 = a2;
            i2 = i;
        }
    }
    if best_area2 <= (1e-5 * diag * diag).powi(2) {
        return None;
    }
    let plane_n = e01.cross(orig_pos[i2].sub(orig_pos[i0])).normalize();
    let mut i3 = i0;
    let mut best_h = -1.0_f64;
    for i in 0..n {
        if i == i0 || i == i1 || i == i2 {
            continue;
        }
        let h = orig_pos[i].sub(orig_pos[i0]).dot(plane_n).abs();
        if h > best_h {
            best_h = h;
            i3 = i;
        }
    }
    if best_h <= 1e-5 * diag {
        return None;
    }

    let interior = orig_pos[i0]
        .add(orig_pos[i1])
        .add(orig_pos[i2])
        .add(orig_pos[i3])
        .scale(0.25);

    let mut faces: Vec<HullFace> = vec![
        make_hull_face(orig_pos, i0, i1, i2, interior)?,
        make_hull_face(orig_pos, i0, i1, i3, interior)?,
        make_hull_face(orig_pos, i1, i2, i3, interior)?,
        make_hull_face(orig_pos, i2, i0, i3, interior)?,
    ];

    // 2. Deterministic incremental beneath-beyond 3D convex hull.
    let eps = 1e-6 * diag;
    for p_idx in 0..n {
        if p_idx == i0 || p_idx == i1 || p_idx == i2 || p_idx == i3 {
            continue;
        }
        let p = orig_pos[p_idx];
        let mut vis_mask = vec![false; faces.len()];
        let mut any_vis = false;
        for (fi, f) in faces.iter().enumerate() {
            if p.sub(orig_pos[f.v[0]]).dot(f.normal) > eps {
                vis_mask[fi] = true;
                any_vis = true;
            }
        }
        if !any_vis {
            continue;
        }

        // Collect directed edges of visible faces; horizon edges are those whose reverse is not visible.
        let mut vis_edges: HashMap<(usize, usize), usize> = HashMap::new();
        for (fi, f) in faces.iter().enumerate() {
            if vis_mask[fi] {
                for k in 0..3 {
                    let a = f.v[k];
                    let b = f.v[(k + 1) % 3];
                    *vis_edges.entry((a, b)).or_insert(0) += 1;
                }
            }
        }
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        for (&(a, b), _) in &vis_edges {
            if !vis_edges.contains_key(&(b, a)) {
                horizon.push((a, b));
            }
        }
        if horizon.len() < 3 {
            continue;
        }
        // Sort horizon edges deterministically before constructing new faces.
        horizon.sort_unstable();

        let mut new_faces: Vec<HullFace> = Vec::with_capacity(horizon.len());
        let mut all_valid = true;
        for (a, b) in horizon {
            match make_hull_face(orig_pos, a, b, p_idx, interior) {
                Some(nf) => new_faces.push(nf),
                None => {
                    all_valid = false;
                    break;
                }
            }
        }
        if !all_valid {
            continue;
        }

        let mut kept: Vec<HullFace> = Vec::with_capacity(faces.len() + new_faces.len());
        for (fi, f) in faces.into_iter().enumerate() {
            if !vis_mask[fi] {
                kept.push(f);
            }
        }
        kept.extend(new_faces);
        faces = kept;
    }

    if faces.len() < 4 {
        return None;
    }

    // 3. Verify the shape is compact enough (no deep macro concavities like arches or rings).
    let hull_tris: Vec<[usize; 3]> = faces.iter().map(|f| f.v).collect();
    let orig_vol = signed_mesh_volume(orig_pos, tri_vids).abs();
    let hull_vol = signed_mesh_volume(orig_pos, &hull_tris).abs();
    if hull_vol <= 1e-12 || orig_vol < 0.78 * hull_vol {
        return None;
    }
    let max_depth = 0.12 * diag;
    for &p in orig_pos {
        let mut min_plane_dist = f64::INFINITY;
        for f in &faces {
            let d = orig_pos[f.v[0]].sub(p).dot(f.normal);
            if d < min_plane_dist {
                min_plane_dist = d;
            }
        }
        if min_plane_dist > max_depth {
            return None;
        }
    }

    // 4. Compute corner-angle-weighted welded outward normals & miter-clamped extrusion on hull.
    let mut wn_acc = vec![Vec3::ZERO; n];
    for f in &faces {
        let [a, b, c] = f.v;
        let vs = [orig_pos[a], orig_pos[b], orig_pos[c]];
        for ci in 0..3 {
            let e1 = vs[(ci + 1) % 3].sub(vs[ci]);
            let e2 = vs[(ci + 2) % 3].sub(vs[ci]);
            let l1 = e1.length();
            let l2 = e2.length();
            let ang = if l1 > 1e-12 && l2 > 1e-12 {
                e1.scale(1.0 / l1)
                    .dot(e2.scale(1.0 / l2))
                    .clamp(-1.0, 1.0)
                    .acos()
                    .max(1e-4)
            } else {
                1e-4
            };
            wn_acc[f.v[ci]] = wn_acc[f.v[ci]].add(f.normal.scale(ang));
        }
    }
    let mut wn = vec![Vec3::ZERO; n];
    for i in 0..n {
        let len = wn_acc[i].length();
        if len > 1e-9 {
            wn[i] = wn_acc[i].scale(1.0 / len);
        }
    }
    let mut min_cos = vec![1.0_f64; n];
    for f in &faces {
        for &vid in &f.v {
            let c = wn[vid].dot(f.normal);
            if c > 0.1 {
                min_cos[vid] = min_cos[vid].min(c);
            }
        }
    }

    let mut pushed = vec![Vec3::ZERO; n];
    for i in 0..n {
        if wn[i].length_sq() > 1e-9 {
            let miter = (1.0 / min_cos[i].clamp(0.55, 1.0)).min(1.85);
            pushed[i] = orig_pos[i].add(wn[i].scale(width_m * miter));
        }
    }

    let mut out_tris = Vec::with_capacity(faces.len());
    for f in &faces {
        let [a, b, c] = f.v;
        let fv = [pushed[a], pushed[c], pushed[b]];
        let raw_n = fv[1].sub(fv[0]).cross(fv[2].sub(fv[0]));
        let n_len = raw_n.length();
        let f_normal = if n_len > 1e-12 {
            raw_n.scale(1.0 / n_len)
        } else {
            f.normal.scale(-1.0)
        };
        let f_vnormals = [wn[a].scale(-1.0), wn[c].scale(-1.0), wn[b].scale(-1.0)];
        out_tris.push(OutlineTriangle {
            v: fv,
            normal: f_normal,
            v_normals: f_vnormals,
            uv: [[0.0, 0.0]; 3],
            joints: None,
            weights: None,
        });
    }

    let mesh = OutlineMesh {
        part_idx,
        part_name: part_mesh.name.clone(),
        width_m,
        hull_triangles: out_tris.len(),
        triangles: out_tris,
    };
    if is_closed_outline_hull(&mesh) {
        Some(mesh)
    } else {
        None
    }
}

/// Build inverted-hull outline meshes for every outlined part in `scene`.
pub fn build_outline_scene(scene: &SceneMesh, config: &ToonConfig) -> Vec<OutlineMesh> {
    build_outline_scene_opts(scene, config, true)
}

/// Like [`build_outline_scene`], with or without the slice 11b contact lines at joints.
pub fn build_outline_scene_opts(scene: &SceneMesh, config: &ToonConfig, contact_lines: bool) -> Vec<OutlineMesh> {
    let mut out = Vec::new();
    let default_width = config.effective_outline_m(scene);
    let mut widths: Vec<Option<f64>> = Vec::with_capacity(scene.meshes.len());
    for (mi, pm) in scene.meshes.iter().enumerate() {
        // Slice 23b: small parts get a thinner outline (or none), so they keep their colour.
        // Joint lines keep the part's full width (a thinner one would let short loops, such as
        // round every rivet, pass their minimum length), and none where the outline is dropped.
        let w = crate::outline_small::outline_width(pm, default_width);
        widths.push(w.and(pm.outline.resolve(default_width)));
        if let Some(width_m) = w {
            let mesh = build_outline_mesh(pm, mi, width_m);
            if !mesh.triangles.is_empty() {
                out.push(mesh);
            }
        }
    }
    if !contact_lines {
        return out;
    }
    // Slice 11b: lines along the joints where outlined parts meet, added to one part's outline.
    for (mi, tubes) in crate::contact_lines::contact_tubes(scene, &widths).into_iter().enumerate() {
        if tubes.is_empty() {
            continue;
        }
        match out.iter_mut().find(|m| m.part_idx == mi) {
            Some(m) => m.triangles.extend(tubes),
            None => out.push(OutlineMesh {
                part_idx: mi,
                part_name: scene.meshes[mi].name.clone(),
                width_m: widths[mi].unwrap_or(0.0),
                hull_triangles: 0,
                triangles: tubes,
            }),
        }
    }
    out
}

/// Total triangle count across all generated outline hulls.
pub fn total_outline_triangles(outlines: &[OutlineMesh]) -> usize {
    outlines.iter().map(|m| m.triangles.len()).sum()
}

/// Verify that an outline hull is watertight (every directed edge `(a, b)` has a matching
/// opposite directed edge `(b, a)` with zero unmatched boundary edges).
pub fn is_closed_outline_hull(mesh: &OutlineMesh) -> bool {
    if mesh.triangles.is_empty() {
        return false;
    }
    let mut directed_edges: HashMap<((i64, i64, i64), (i64, i64, i64)), i32> =
        HashMap::with_capacity(mesh.triangles.len() * 3);
    for tri in &mesh.triangles {
        let q = [quantize_pos(tri.v[0]), quantize_pos(tri.v[1]), quantize_pos(tri.v[2])];
        for i in 0..3 {
            let a = q[i];
            let b = q[(i + 1) % 3];
            if a == b {
                continue;
            }
            *directed_edges.entry((a, b)).or_insert(0) += 1;
            *directed_edges.entry((b, a)).or_insert(0) -= 1;
        }
    }
    directed_edges.values().all(|&count| count == 0)
}

/// Build an intentionally unwelded (split-normal) hull used to verify that `outline_gap` catches
/// corner splits in unit tests.
#[cfg(test)]
pub fn build_split_normal_outline_mesh(
    part_mesh: &PartMesh,
    part_idx: usize,
    width_m: f64,
) -> OutlineMesh {
    let mut out_tris = Vec::with_capacity(part_mesh.triangles.len());
    for tri in &part_mesh.triangles {
        let n = tri.normal;
        let pushed = [
            tri.v[0].add(n.scale(width_m)),
            tri.v[1].add(n.scale(width_m)),
            tri.v[2].add(n.scale(width_m)),
        ];
        let fv = [pushed[0], pushed[2], pushed[1]];
        out_tris.push(OutlineTriangle {
            v: fv,
            normal: n.scale(-1.0),
            v_normals: [n.scale(-1.0); 3],
            uv: [tri.uv[0], tri.uv[2], tri.uv[1]],
            joints: None,
            weights: None,
        });
    }
    OutlineMesh {
        part_idx,
        part_name: part_mesh.name.clone(),
        width_m,
        hull_triangles: out_tris.len(),
        triangles: out_tris,
    }
}
