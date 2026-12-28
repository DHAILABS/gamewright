//! Slice 68 item 2: propagate body shape keys onto `follow_skin=True` bound parts
//! (cloth, stiff, rigid, layered `over=`, hair/beards/hats, and multi-part groups),
//! and evaluate per-key weight-1 fit for `report["apparel"]`.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::apparel_fit::{
    classify_part_stiffness, quant_key, query_point_against_layer, resolve_body_vert_mask,
    ApparelBindOptions, TriSpatialGrid, WeldedSkinnedMesh, CONTACT_TOLERANCE_M,
};
use crate::math::{round4, Aabb, Vec3};
use crate::morph::{MorphSource, MorphSpec, ResolvedMorphTarget};
use crate::person::PersonReport;
use crate::rig::Skeleton;
use crate::scene::{Part, PartMesh, Primitive};

/// Slice 68 item 2: exact location of the deepest penetration at weight 1 of a morph key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyDeepestWhere {
    pub region: String,
    pub against: String,
    pub point_m: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_point_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_point_name: Option<String>,
}

/// Slice 68 item 2: per-morph-key garment fit summary at weight 1 (added to `report["apparel"]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyFitReport {
    pub points_inside: usize,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deepest_where: Option<KeyDeepestWhere>,
}

/// Welded vertex positions of `pm` at weight 1 of `mt`.
pub(crate) fn welded_verts_at_morph(
    w: &WeldedSkinnedMesh,
    mt: &ResolvedMorphTarget,
) -> Vec<Vec3> {
    let mut out = w.rest_verts.clone();
    let mut seen = vec![false; out.len()];
    for (ti, &[a, b, c]) in w.tris.iter().enumerate() {
        let orig_ti = w.orig_tri_idx[ti];
        if let Some(dp) = mt.tri_pos_deltas.get(orig_ti) {
            for (k, vi) in [a, b, c].into_iter().enumerate() {
                if !seen[vi] {
                    seen[vi] = true;
                    out[vi] = w.rest_verts[vi].add(dp[k]);
                }
            }
        }
    }
    out
}

/// Per-vertex displacement `v_key - v_rest` on a welded mesh for `mt`.
fn welded_deltas_at_morph(w: &WeldedSkinnedMesh, mt: &ResolvedMorphTarget) -> Vec<Vec3> {
    let mut out = vec![Vec3::ZERO; w.rest_verts.len()];
    let mut seen = vec![false; out.len()];
    for (ti, &[a, b, c]) in w.tris.iter().enumerate() {
        let orig_ti = w.orig_tri_idx[ti];
        if let Some(dp) = mt.tri_pos_deltas.get(orig_ti) {
            for (k, vi) in [a, b, c].into_iter().enumerate() {
                if !seen[vi] {
                    seen[vi] = true;
                    out[vi] = dp[k];
                }
            }
        }
    }
    out
}

/// Compute AABB of all welded vertices whose delta exceeds `1e-6 m`, padded by `pad`.
/// Returns `None` if no vertex moved.
fn moved_aabb(rest: &[Vec3], deltas: &[Vec3], pad: f64) -> Option<Aabb> {
    let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut any = false;
    for (&r, &d) in rest.iter().zip(deltas.iter()) {
        if d.length_sq() > 1e-12 {
            any = true;
            let k = r.add(d);
            for p in [r, k] {
                min_p.x = min_p.x.min(p.x);
                min_p.y = min_p.y.min(p.y);
                min_p.z = min_p.z.min(p.z);
                max_p.x = max_p.x.max(p.x);
                max_p.y = max_p.y.max(p.y);
                max_p.z = max_p.z.max(p.z);
            }
        }
    }
    if !any {
        return None;
    }
    Some(Aabb {
        min: Vec3::new(min_p.x - pad, min_p.y - pad, min_p.z - pad),
        max: Vec3::new(max_p.x + pad, max_p.y + pad, max_p.z + pad),
    })
}

fn verts_aabb(verts: &[Vec3]) -> Aabb {
    let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &p in verts {
        min_p.x = min_p.x.min(p.x);
        min_p.y = min_p.y.min(p.y);
        min_p.z = min_p.z.min(p.z);
        max_p.x = max_p.x.max(p.x);
        max_p.y = max_p.y.max(p.y);
        max_p.z = max_p.z.max(p.z);
    }
    Aabb {
        min: min_p,
        max: max_p,
    }
}

#[inline]
fn aabb_overlaps(a: &Aabb, b: &Aabb) -> bool {
    a.min.x <= b.max.x
        && a.max.x >= b.min.x
        && a.min.y <= b.max.y
        && a.max.y >= b.min.y
        && a.min.z <= b.max.z
        && a.max.z >= b.min.z
}

#[derive(Clone, Copy)]
enum VertTie {
    Body {
        pts: [usize; 3],
        bary: [f64; 3],
    },
    Layer {
        layer_idx: usize,
        pts: [usize; 3],
        bary: [f64; 3],
    },
}

struct PreparedOverLayer {
    welded: WeldedSkinnedMesh,
    outer_tris: Vec<[usize; 3]>,
    rest_grid: TriSpatialGrid,
    /// `key_name -> welded deltas` for each body key present on this inner layer.
    key_deltas: HashMap<String, Vec<Vec3>>,
    /// Lazily built weight-1 `TriSpatialGrid` per key.
    key_grids: HashMap<String, TriSpatialGrid>,
}

/// Detect double-sided thin cloth sheet pairs `(inner_vi -> (outer_vi, thickness))`.
fn detect_cloth_partners(
    verts: &[Vec3],
    norms: &[Vec3],
    body_grid: &TriSpatialGrid,
) -> Vec<Option<(usize, f64)>> {
    let nv = verts.len();
    let mut partner = vec![None; nv];
    if nv == 0 || nv > 20_000 {
        return partner;
    }
    let mut cell_verts: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(nv);
    let inv_c = 1.0 / 0.012;
    for (i, &p) in verts.iter().enumerate() {
        cell_verts
            .entry((
                (p.x * inv_c).floor() as i32,
                (p.y * inv_c).floor() as i32,
                (p.z * inv_c).floor() as i32,
            ))
            .or_default()
            .push(i);
    }
    for i in 0..nv {
        let p = verts[i];
        let ni = norms[i];
        let (_, _, nb, _, _, _) = body_grid.closest(p);
        if ni.dot(nb) >= -0.35 {
            continue;
        }
        let cx = (p.x * inv_c).floor() as i32;
        let cy = (p.y * inv_c).floor() as i32;
        let cz = (p.z * inv_c).floor() as i32;
        let mut best_j = None;
        let mut best_d = 0.008_f64;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = cell_verts.get(&(cx + dx, cy + dy, cz + dz)) {
                        for &j in bucket {
                            if j == i || norms[j].dot(ni) > -0.65 {
                                continue;
                            }
                            let d = verts[j].sub(p).length();
                            if d < best_d && verts[j].sub(p).dot(nb) > 0.0 {
                                best_d = d;
                                best_j = Some(j);
                            }
                        }
                    }
                }
            }
        }
        if let Some(j) = best_j {
            partner[i] = Some((j, best_d));
        }
    }
    partner
}

/// Find connected components of welded vertices via triangle adjacency (for rigid pieces).
fn connected_components(nv: usize, adj: &[BTreeSet<usize>]) -> Vec<Vec<usize>> {
    let mut visited = vec![false; nv];
    let mut comps = Vec::new();
    let mut q = VecDeque::new();
    for start in 0..nv {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        q.push_back(start);
        let mut comp = Vec::new();
        while let Some(u) = q.pop_front() {
            comp.push(u);
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    q.push_back(v);
                }
            }
        }
        comps.push(comp);
    }
    comps
}

/// Push a single point `p` outside a closed body grid when `sd_b < trigger`, handling thin folds.
fn push_outside_body(
    p: Vec3,
    q_b: Vec3,
    n_b: Vec3,
    target_clear: f64,
    body_grid: &TriSpatialGrid,
) -> Vec3 {
    let mut cand = q_b.add(n_b.scale(target_clear + 0.0006));
    if body_grid.signed_distance_closed(cand).4 < 0.0005 {
        let rad = Vec3::new(
            p.x,
            0.0,
            if p.z >= 0.0 {
                p.z.max(0.05)
            } else {
                p.z.min(-0.05)
            },
        );
        let rlen = rad.length();
        let dir = if rlen > 1e-6 {
            rad.scale(1.0 / rlen)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        let hits = body_grid.ray_hits(p, dir, 0.25);
        if let Some(last_hit) = hits.last() {
            cand = p.add(dir.scale(last_hit.0 + target_clear + 0.001));
        } else {
            for _ in 0..4 {
                let (_, q2, n2, _, sd2) = body_grid.signed_distance_closed(cand);
                if sd2 >= 0.0005 {
                    break;
                }
                cand = q2.add(n2.scale(target_clear + 0.001));
            }
        }
    }
    // Keep foot soles from plunging below the ground plane.
    if n_b.y < -0.65 && q_b.y < 0.008 && cand.y < -0.0035 {
        cand.y = -0.0035;
    }
    cand
}

/// Propagate every shape key on `body` onto a single `follow_skin=True` bound garment part.
#[allow(clippy::too_many_arguments)]
pub(crate) fn propagate_body_keys_to_part(
    body: &Part,
    skel: &Skeleton,
    bound: &mut Part,
    orig_garment: &Part,
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
    opts: &ApparelBindOptions,
) {
    if body.game.morphs.is_empty() {
        return;
    }
    let mut one = [bound.clone()];
    let orig_one = [orig_garment.clone()];
    propagate_body_keys_to_parts(
        body,
        skel,
        &mut one,
        &orig_one,
        over,
        point_map,
        anchors,
        clearance_m,
        opts,
        false,
    );
    *bound = one.into_iter().next().unwrap();
}

/// Propagate every shape key on `body` onto one or more `follow_skin=True` bound parts
/// (optionally synchronizing shared seam vertices across parts in a group).
#[allow(clippy::too_many_arguments)]
pub(crate) fn propagate_body_keys_to_parts(
    body: &Part,
    skel: &Skeleton,
    bound_parts: &mut [Part],
    orig_parts: &[Part],
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
    opts: &ApparelBindOptions,
    sync_group_seams: bool,
) {
    if body.game.morphs.is_empty() || bound_parts.is_empty() {
        return;
    }

    let person_meta: Option<&PersonReport> = match &body.primitive {
        Primitive::Cage(bc) => bc.person_meta.as_deref(),
        _ => None,
    };

    // Build body mesh (with resolved morphs) and rest spatial grid once.
    let body_name = body.name.clone().unwrap_or_else(|| "person_body".to_string());
    let body_pm = body.build_mesh(body_name.clone(), body_name);
    if body_pm.morph_targets.is_empty() {
        return;
    }
    let body_w = WeldedSkinnedMesh::from_part_mesh(&body_pm, person_meta);
    let body_rest_grid = TriSpatialGrid::build(&body_w.rest_verts, &body_w.tris, 0.045);

    // Map body `_POINT` index (`0..n_body_pts`) -> welded vertex index for explicit `point_map`/`anchors`.
    let mut point_id_to_body_vi: HashMap<usize, usize> = HashMap::new();
    if point_map.is_some() || anchors.is_some() {
        for (ti, &[a, b, c]) in body_w.tris.iter().enumerate() {
            let orig_ti = body_w.orig_tri_idx[ti];
            if let Some(pids) = body_pm.tri_point_ids.get(orig_ti) {
                point_id_to_body_vi.entry(pids[0] as usize).or_insert(a);
                point_id_to_body_vi.entry(pids[1] as usize).or_insert(b);
                point_id_to_body_vi.entry(pids[2] as usize).or_insert(c);
            }
        }
    }

    // Optional region filter mask (`regions=`) on body triangles.
    let has_region_filter = !opts.regions.is_empty();
    let mut allowed_tri_flags: Vec<bool> = Vec::new();
    let mut allowed_tris: Vec<[usize; 3]> = Vec::new();
    if has_region_filter {
        let mask = resolve_body_vert_mask(&body_w, Some(skel), &opts.regions, &[]);
        allowed_tri_flags = Vec::with_capacity(body_w.tris.len());
        for &[a, b, c] in &body_w.tris {
            let ok = usize::from(mask[a]) + usize::from(mask[b]) + usize::from(mask[c]) >= 2;
            allowed_tri_flags.push(ok);
            if ok {
                allowed_tris.push([a, b, c]);
            }
        }
    }
    let allowed_body_grid: Option<TriSpatialGrid> = if has_region_filter && !allowed_tris.is_empty()
    {
        Some(TriSpatialGrid::build(&body_w.rest_verts, &allowed_tris, 0.045))
    } else {
        None
    };

    // Precompute body key deltas and moved-region AABBs once for every key.
    let key_names: Vec<String> = body_pm.morph_targets.iter().map(|m| m.name.clone()).collect();
    let n_keys = key_names.len();
    let body_key_deltas: Vec<Vec<Vec3>> = body_pm
        .morph_targets
        .iter()
        .map(|mt| welded_deltas_at_morph(&body_w, mt))
        .collect();
    let body_key_moved_aabb: Vec<Option<Aabb>> = body_key_deltas
        .iter()
        .map(|ds| moved_aabb(&body_w.rest_verts, ds, 0.05))
        .collect();
    let mut body_key_grids: Vec<Option<TriSpatialGrid>> = (0..n_keys).map(|_| None).collect();

    // Prepare `over=` inner layers (rest grids + their own per-key deltas if they already carry keys).
    let mut over_layers: Vec<PreparedOverLayer> = Vec::with_capacity(over.len());
    for (li, lp) in over.iter().enumerate() {
        let lname = lp.name.clone().unwrap_or_else(|| format!("layer_{li}"));
        let lpm = lp.build_mesh(lname.clone(), lname);
        let lw = WeldedSkinnedMesh::from_part_mesh(&lpm, None);
        let outer_tris = lw.outer_tris_against_body(&body_rest_grid);
        let rest_grid = TriSpatialGrid::build(&lw.rest_verts, &outer_tris, 0.045);
        let mut key_deltas = HashMap::new();
        for mt in &lpm.morph_targets {
            key_deltas.insert(mt.name.clone(), welded_deltas_at_morph(&lw, mt));
        }
        over_layers.push(PreparedOverLayer {
            welded: lw,
            outer_tris,
            rest_grid,
            key_deltas,
            key_grids: HashMap::new(),
        });
    }

    let body_clear = clearance_m.unwrap_or(0.0030).max(0.0015);
    let layer_clear = clearance_m.unwrap_or(0.0040).max(0.0015);
    let body_trigger = clearance_m.map_or(0.0012, |c| (c - 0.0002).max(0.0010));
    let layer_trigger = clearance_m.map_or(0.0038, |c| (c - 0.0002).max(0.0010));

    // Prepare welded geometry, ties, stiffness class, and cloth partners for each bound part.
    struct PartKeyPrep {
        rest_verts: Vec<Vec3>,
        tri_vidx: Vec<[usize; 3]>,
        is_rigid: bool,
        /// Per-key output welded vertex positions (`key_verts[ki][vi]`).
        key_verts: Vec<Vec<Vec3>>,
    }

    let mut preps: Vec<PartKeyPrep> = Vec::with_capacity(bound_parts.len());

    for (pi, bp) in bound_parts.iter().enumerate() {
        let pname = bp.name.clone().unwrap_or_else(|| format!("garment_{pi}"));
        let g_pm = bp.build_mesh(pname.clone(), pname);
        let n_tris = g_pm.triangles.len();
        let is_rigid = classify_part_stiffness(&g_pm) == "rigid";

        let mut vert_map: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n_tris);
        let mut rest_verts: Vec<Vec3> = Vec::with_capacity(n_tris);
        let mut tri_vidx: Vec<[usize; 3]> = Vec::with_capacity(n_tris);
        let mut norms_acc: Vec<Vec3> = Vec::with_capacity(n_tris);

        for tri in &g_pm.triangles {
            let mut idx = [0usize; 3];
            for c in 0..3 {
                let p = tri.v[c];
                let vi = *vert_map.entry(quant_key(p)).or_insert_with(|| {
                    let id = rest_verts.len();
                    rest_verts.push(p);
                    norms_acc.push(Vec3::ZERO);
                    id
                });
                idx[c] = vi;
                norms_acc[vi] = norms_acc[vi].add(tri.normal);
            }
            tri_vidx.push(idx);
        }
        let nv = rest_verts.len();
        let aabb = verts_aabb(&rest_verts);

        // Build adjacency.
        let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nv];
        for &[a, b, c] in &tri_vidx {
            if a != b {
                adj[a].insert(b);
                adj[b].insert(a);
            }
            if b != c {
                adj[b].insert(c);
                adj[c].insert(b);
            }
            if c != a {
                adj[c].insert(a);
                adj[a].insert(c);
            }
        }
        let g_norms: Vec<Vec3> = (0..nv)
            .map(|i| {
                let l = norms_acc[i].length();
                if l > 1e-12 {
                    norms_acc[i].scale(1.0 / l)
                } else {
                    body_rest_grid.closest(rest_verts[i]).2
                }
            })
            .collect();

        // Map welded vertex `vi` -> original cage vertex index for explicit `anchors` / `point_map`.
        let mut vi_to_cage_idx: Vec<Option<usize>> = vec![None; nv];
        if point_map.is_some() || anchors.is_some() {
            if let Some(orig_p) = orig_parts.get(pi) {
                if let Primitive::Cage(ref ocage) = orig_p.primitive {
                    // Match via bound cage verts if still Cage, else original cage verts.
                    if let Primitive::Cage(ref bcage) = bp.primitive {
                        for (ci, &cv) in bcage.poly.verts.iter().enumerate() {
                            let wp = bp.transform.transform_point(cv);
                            if let Some(&vi) = vert_map.get(&quant_key(wp)) {
                                vi_to_cage_idx[vi] = Some(ci);
                            }
                        }
                    } else {
                        for (ci, &cv) in ocage.poly.verts.iter().enumerate() {
                            let wp = orig_p.transform.transform_point(cv);
                            if let Some(&vi) = vert_map.get(&quant_key(wp)) {
                                vi_to_cage_idx[vi] = Some(ci);
                            }
                        }
                    }
                }
            }
        }

        // Compute per-vertex tie (explicit anchor -> explicit point_map -> over layer -> body).
        let mut ties: Vec<VertTie> = Vec::with_capacity(nv);
        for vi in 0..nv {
            let p = rest_verts[vi];
            // 1. Explicit barycentric anchor.
            if let Some(amap) = anchors {
                if let Some(ci) = vi_to_cage_idx[vi] {
                    if let Some(&(bpts, bwts)) = amap.get(&ci) {
                        if let (Some(&v0), Some(&v1), Some(&v2)) = (
                            point_id_to_body_vi.get(&bpts[0]),
                            point_id_to_body_vi.get(&bpts[1]),
                            point_id_to_body_vi.get(&bpts[2]),
                        ) {
                            ties.push(VertTie::Body {
                                pts: [v0, v1, v2],
                                bary: bwts,
                            });
                            continue;
                        }
                    }
                }
            }
            // 2. Explicit single-point map.
            if let Some(pmap) = point_map {
                if let Some(ci) = vi_to_cage_idx[vi] {
                    if let Some(&bp_id) = pmap.get(&ci) {
                        if let Some(&bvi) = point_id_to_body_vi.get(&bp_id) {
                            ties.push(VertTie::Body {
                                pts: [bvi, bvi, bvi],
                                bary: [1.0, 0.0, 0.0],
                            });
                            continue;
                        }
                    }
                }
            }
            // 3. Nearest `over=` inner layer within 3 cm (outermost -> innermost) that carries keys.
            let mut layer_tie: Option<VertTie> = None;
            let mut best_layer_d = 0.030_f64;
            for (li, ol) in over_layers.iter().enumerate().rev() {
                if ol.outer_tris.is_empty() || ol.key_deltas.is_empty() {
                    continue;
                }
                let (lti, _, _, lbary, ldist, on_b) = ol.rest_grid.closest(p);
                if ldist < best_layer_d && (!on_b || ldist < 0.012) {
                    best_layer_d = ldist;
                    layer_tie = Some(VertTie::Layer {
                        layer_idx: li,
                        pts: ol.outer_tris[lti],
                        bary: lbary,
                    });
                }
            }
            if let Some(lt) = layer_tie {
                ties.push(lt);
                continue;
            }
            // 4. Closest point on body surface (restricted to `opts.regions` when configured).
            if let Some(ref agrid) = allowed_body_grid {
                let (ati, _, _, abary, _, _) = agrid.closest(p);
                ties.push(VertTie::Body {
                    pts: allowed_tris[ati],
                    bary: abary,
                });
            } else {
                let (bti, _, _, bbary, _, _) = body_rest_grid.closest(p);
                ties.push(VertTie::Body {
                    pts: body_w.tris[bti],
                    bary: bbary,
                });
            }
        }

        let comps = if is_rigid {
            connected_components(nv, &adj)
        } else {
            Vec::new()
        };
        let cloth_partner = if is_rigid {
            Vec::new()
        } else {
            detect_cloth_partners(&rest_verts, &g_norms, &body_rest_grid)
        };

        let mut key_verts: Vec<Vec<Vec3>> = Vec::with_capacity(n_keys);

        for ki in 0..n_keys {
            let kname = &key_names[ki];
            let b_deltas = &body_key_deltas[ki];

            // Compute raw tie-blended deltas for every vertex.
            let mut raw_deltas = vec![Vec3::ZERO; nv];
            let mut any_tie_moved = false;
            for vi in 0..nv {
                let d = match ties[vi] {
                    VertTie::Body { pts, bary } => b_deltas[pts[0]]
                        .scale(bary[0])
                        .add(b_deltas[pts[1]].scale(bary[1]))
                        .add(b_deltas[pts[2]].scale(bary[2])),
                    VertTie::Layer {
                        layer_idx,
                        pts,
                        bary,
                    } => {
                        if let Some(ld) = over_layers[layer_idx].key_deltas.get(kname) {
                            ld[pts[0]]
                                .scale(bary[0])
                                .add(ld[pts[1]].scale(bary[1]))
                                .add(ld[pts[2]].scale(bary[2]))
                        } else {
                            // Inner layer didn't carry this key; fall back to body closest.
                            let (bti, _, _, bbary, _, _) = body_rest_grid.closest(rest_verts[vi]);
                            let bpts = body_w.tris[bti];
                            b_deltas[bpts[0]]
                                .scale(bbary[0])
                                .add(b_deltas[bpts[1]].scale(bbary[1]))
                                .add(b_deltas[bpts[2]].scale(bbary[2]))
                        }
                    }
                };
                if d.length_sq() > 1e-14 {
                    any_tie_moved = true;
                }
                raw_deltas[vi] = d;
            }

            // Fast skip: if neither any garment tie moved nor any nearby body vertex moved
            // (e.g. nose key on trousers), exact zero delta with zero spatial grid work!
            let body_near = body_key_moved_aabb[ki]
                .as_ref()
                .is_some_and(|ma| aabb_overlaps(ma, &aabb));
            if !any_tie_moved && !body_near {
                key_verts.push(rest_verts.clone());
                continue;
            }

            // Lazily build weight-1 body grid (shared across all parts in a group).
            if opts.push && body_key_grids[ki].is_none() {
                let b_v1: Vec<Vec3> = body_w
                    .rest_verts
                    .iter()
                    .zip(b_deltas.iter())
                    .map(|(&r, &d)| r.add(d))
                    .collect();
                body_key_grids[ki] = Some(TriSpatialGrid::build(&b_v1, &body_w.tris, 0.045));
            }
            // Lazily build weight-1 grids for each `over=` inner layer.
            if opts.push {
                for ol in &mut over_layers {
                    if ol.outer_tris.is_empty() || ol.key_grids.contains_key(kname) {
                        continue;
                    }
                    let lv1: Vec<Vec3> = if let Some(ld) = ol.key_deltas.get(kname) {
                        ol.welded
                            .rest_verts
                            .iter()
                            .zip(ld.iter())
                            .map(|(&r, &d)| r.add(d))
                            .collect()
                    } else {
                        ol.welded.rest_verts.clone()
                    };
                    let lgrid = TriSpatialGrid::build(&lv1, &ol.outer_tris, 0.045);
                    ol.key_grids.insert(kname.clone(), lgrid);
                }
            }

            if is_rigid {
                // Rigid parts: each connected piece translates rigidly by the mean of its ties'
                // deltas (+ one uniform outward shift ONLY if any vertex would land inside the
                // weight-1 body/layer). Every pairwise distance is preserved to 0.000000 mm!
                let mut v_out = rest_verts.clone();
                let b_grid_1 = body_key_grids[ki].as_ref();
                for comp in &comps {
                    if comp.is_empty() {
                        continue;
                    }
                    let mut sum_d = Vec3::ZERO;
                    for &vi in comp {
                        sum_d = sum_d.add(raw_deltas[vi]);
                    }
                    let mut piece_d = sum_d.scale(1.0 / (comp.len() as f64));

                    if opts.push {
                        if let Some(bg1) = b_grid_1 {
                            let mut n_acc = Vec3::ZERO;
                            let mut max_pen_body = 0.0_f64;
                            let mut max_pen_layer = 0.0_f64;
                            for &vi in comp {
                                let p = rest_verts[vi].add(piece_d);
                                let (bti, qb, nb, _, sd_b) = bg1.signed_distance_closed(p);
                                n_acc = n_acc.add(nb);
                                let allowed = !has_region_filter
                                    || allowed_tri_flags.get(bti).copied().unwrap_or(false);
                                if allowed && sd_b < -CONTACT_TOLERANCE_M {
                                    let need = body_clear + 0.0005 - sd_b;
                                    if need > max_pen_body {
                                        max_pen_body = need;
                                    }
                                }
                                for ol in &over_layers {
                                    if let Some(lg1) = ol.key_grids.get(kname) {
                                        if let Some((sd_l, _, _, _, _)) =
                                            query_point_against_layer(p, qb, nb, sd_b, lg1)
                                        {
                                            if sd_l < -CONTACT_TOLERANCE_M {
                                                let need = layer_clear + 0.0005 - sd_l;
                                                if need > max_pen_layer {
                                                    max_pen_layer = need;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            let need_shift = max_pen_body.max(max_pen_layer);
                            if need_shift > 0.0 {
                                let nl = n_acc.length();
                                // Only apply uniform outward push for one-sided rigid pieces (like
                                // a belt buckle where normals align); wrapping shells (like a rigid
                                // helmet whose L/R normals cancel) keep pure mean-tie translation
                                // and rely on their hide mask for covered skin.
                                if nl > 0.35 * (comp.len() as f64) {
                                    piece_d = piece_d.add(n_acc.scale(need_shift / nl));
                                }
                            }
                        }
                    }

                    for &vi in comp {
                        v_out[vi] = rest_verts[vi].add(piece_d);
                    }
                }
                key_verts.push(v_out);
            } else {
                // Cloth & stiff parts: tie-blended deltas + weight-1 clearance push-out against
                // weight-1 body and weight-1 `over=` inner layers.
                let mut v_out: Vec<Vec3> = rest_verts
                    .iter()
                    .zip(raw_deltas.iter())
                    .map(|(&r, &d)| r.add(d))
                    .collect();

                if opts.push {
                    if let Some(bg1) = body_key_grids[ki].as_ref() {
                        let mut pushed = vec![false; nv];
                        let mut push_dirs = vec![Vec3::ZERO; nv];

                        // Pass 1: push out vertices inside or nearer than clearance to body or `over=` layers.
                        for vi in 0..nv {
                            let mut p = v_out[vi];
                            let (bti, qb, nb, _, sd_b) = bg1.signed_distance_closed(p);
                            let allowed = !has_region_filter
                                || allowed_tri_flags.get(bti).copied().unwrap_or(false);
                            let mut dir = nb;
                            if allowed && sd_b < body_trigger {
                                p = push_outside_body(p, qb, nb, body_clear, bg1);
                                pushed[vi] = true;
                            }

                            // Check each `over=` inner layer at key weight 1.
                            for ol in &over_layers {
                                let Some(lg1) = ol.key_grids.get(kname) else {
                                    continue;
                                };
                                let (bti2, qb2, nb2, _, sd_b2) = bg1.signed_distance_closed(p);
                                if let Some((sd_l, ql, nl, _, _)) =
                                    query_point_against_layer(p, qb2, nb2, sd_b2, lg1)
                                {
                                    if sd_l < layer_trigger {
                                        p = ql.add(nl.scale(layer_clear + 0.0006));
                                        dir = nl;
                                        pushed[vi] = true;
                                        // Re-verify body clearance after layer push.
                                        let (bti3, qb3, nb3, _, sd_b3) =
                                            bg1.signed_distance_closed(p);
                                        let ok3 = !has_region_filter
                                            || allowed_tri_flags.get(bti3).copied().unwrap_or(false);
                                        if ok3 && sd_b3 < body_trigger {
                                            p = push_outside_body(p, qb3, nb3, body_clear, bg1);
                                            dir = nb3;
                                        }
                                    }
                                }
                                let _ = bti2;
                            }

                            v_out[vi] = p;
                            push_dirs[vi] = dir;
                        }

                        // Pass 1b: preserve double-sided thin cloth thickness when inner face was pushed.
                        for vi in 0..nv {
                            if !pushed[vi] {
                                continue;
                            }
                            if let Some((outer_vi, thick)) = cloth_partner[vi] {
                                let d_out = push_dirs[vi];
                                let cur_sep = v_out[outer_vi].sub(v_out[vi]).dot(d_out);
                                if cur_sep < thick {
                                    v_out[outer_vi] =
                                        v_out[outer_vi].add(d_out.scale(thick - cur_sep));
                                    pushed[outer_vi] = true;
                                }
                            }
                        }

                        // Pass 2: smooth transition on pushed vertices + 1-ring neighbors, then
                        // enforce strict clearance clamp so smoothing never pulls a vertex inside.
                        if pushed.iter().any(|&f| f) {
                            let mut smooth_mask = pushed.clone();
                            for vi in 0..nv {
                                if pushed[vi] {
                                    for &nb_i in &adj[vi] {
                                        smooth_mask[nb_i] = true;
                                    }
                                }
                            }
                            let pre_push: Vec<Vec3> = rest_verts
                                .iter()
                                .zip(raw_deltas.iter())
                                .map(|(&r, &d)| r.add(d))
                                .collect();
                            for _ in 0..2 {
                                let cur = v_out.clone();
                                for vi in 0..nv {
                                    if !smooth_mask[vi] || adj[vi].is_empty() {
                                        continue;
                                    }
                                    let mut avg_push = Vec3::ZERO;
                                    for &nb_i in &adj[vi] {
                                        avg_push = avg_push.add(cur[nb_i].sub(pre_push[nb_i]));
                                    }
                                    avg_push = avg_push.scale(1.0 / (adj[vi].len() as f64));
                                    let my_push = cur[vi].sub(pre_push[vi]);
                                    let blend = my_push.scale(0.65).add(avg_push.scale(0.35));
                                    v_out[vi] = pre_push[vi].add(blend);
                                }
                            }
                            // Final strict clamp against weight-1 body and `over=` layers.
                            for vi in 0..nv {
                                if !smooth_mask[vi] {
                                    continue;
                                }
                                let mut p = v_out[vi];
                                let (bti, qb, nb, _, sd_b) = bg1.signed_distance_closed(p);
                                let allowed = !has_region_filter
                                    || allowed_tri_flags.get(bti).copied().unwrap_or(false);
                                if allowed && sd_b < body_trigger {
                                    p = push_outside_body(p, qb, nb, body_clear, bg1);
                                }
                                for ol in &over_layers {
                                    let Some(lg1) = ol.key_grids.get(kname) else {
                                        continue;
                                    };
                                    let (_, qb2, nb2, _, sd_b2) = bg1.signed_distance_closed(p);
                                    if let Some((sd_l, ql, nl, _, _)) =
                                        query_point_against_layer(p, qb2, nb2, sd_b2, lg1)
                                    {
                                        if sd_l < layer_trigger {
                                            p = ql.add(nl.scale(layer_clear + 0.0006));
                                        }
                                    }
                                }
                                v_out[vi] = p;
                            }
                        }
                    }
                }
                key_verts.push(v_out);
            }
        }

        preps.push(PartKeyPrep {
            rest_verts,
            tri_vidx,
            is_rigid,
            key_verts,
        });
    }

    // For multi-part wearable groups, lock shared seam vertices (within 1.5 mm at rest) at every
    // key so seams never crack open at weight 1 (skip rigid parts so they stay strictly rigid).
    if sync_group_seams && preps.len() >= 2 {
        const SEAM_TOL_SQ: f64 = 0.0015 * 0.0015;
        const CELL: f64 = 0.003;
        let inv_cell = 1.0 / CELL;
        let mut global_ref: Vec<(usize, usize)> = Vec::new();
        let mut cell_map: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        for (pi, pr) in preps.iter().enumerate() {
            if pr.is_rigid {
                continue;
            }
            for (vi, &rp) in pr.rest_verts.iter().enumerate() {
                let gid = global_ref.len();
                global_ref.push((pi, vi));
                cell_map
                    .entry((
                        (rp.x * inv_cell).floor() as i32,
                        (rp.y * inv_cell).floor() as i32,
                        (rp.z * inv_cell).floor() as i32,
                    ))
                    .or_default()
                    .push(gid);
            }
        }
        let ng = global_ref.len();
        if ng >= 2 {
            let mut parent: Vec<usize> = (0..ng).collect();
            fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
                while parent[x] != x {
                    parent[x] = parent[parent[x]];
                    x = parent[x];
                }
                x
            }
            for gid in 0..ng {
                let (p1, v1) = global_ref[gid];
                let r1 = preps[p1].rest_verts[v1];
                let cx = (r1.x * inv_cell).floor() as i32;
                let cy = (r1.y * inv_cell).floor() as i32;
                let cz = (r1.z * inv_cell).floor() as i32;
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            if let Some(bucket) = cell_map.get(&(cx + dx, cy + dy, cz + dz)) {
                                for &other in bucket {
                                    if other <= gid {
                                        continue;
                                    }
                                    let (p2, v2) = global_ref[other];
                                    if p1 == p2 {
                                        continue;
                                    }
                                    if r1.sub(preps[p2].rest_verts[v2]).length_sq() <= SEAM_TOL_SQ {
                                        let ra = uf_find(&mut parent, gid);
                                        let rb = uf_find(&mut parent, other);
                                        if ra != rb {
                                            parent[rb] = ra;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for gid in 0..ng {
                clusters.entry(uf_find(&mut parent, gid)).or_default().push(gid);
            }
            for cl in clusters.values().filter(|c| c.len() >= 2) {
                let mut cen = Vec3::ZERO;
                for &gid in cl {
                    let (pi, vi) = global_ref[gid];
                    cen = cen.add(preps[pi].rest_verts[vi]);
                }
                cen = cen.scale(1.0 / (cl.len() as f64));
                let (_, _, n_b, _, _, _) = body_rest_grid.closest(cen);
                for ki in 0..n_keys {
                    let mut best_d = Vec3::ZERO;
                    let mut best_m2 = -1.0_f64;
                    let mut max_out = f64::NEG_INFINITY;
                    for &gid in cl {
                        let (pi, vi) = global_ref[gid];
                        let d = preps[pi].key_verts[ki][vi].sub(preps[pi].rest_verts[vi]);
                        let m2 = d.length_sq();
                        if m2 > best_m2 {
                            best_m2 = m2;
                            best_d = d;
                        }
                        let out_n = d.dot(n_b);
                        if out_n > max_out {
                            max_out = out_n;
                        }
                    }
                    if max_out.is_finite() {
                        let cur_out = best_d.dot(n_b);
                        if max_out > cur_out {
                            best_d = best_d.add(n_b.scale(max_out - cur_out));
                        }
                    }
                    for &gid in cl {
                        let (pi, vi) = global_ref[gid];
                        preps[pi].key_verts[ki][vi] = preps[pi].rest_verts[vi].add(best_d);
                    }
                }
            }
        }
    }

    // Write `MorphSource::TriVerts` specs onto each bound part (in the exact order of body keys).
    for (pi, bp) in bound_parts.iter_mut().enumerate() {
        let pr = &preps[pi];
        let mut new_morphs: Vec<MorphSpec> = Vec::with_capacity(n_keys);
        for ki in 0..n_keys {
            let kv = &pr.key_verts[ki];
            let tri_verts: Vec<[Vec3; 3]> = pr
                .tri_vidx
                .iter()
                .map(|&[a, b, c]| [kv[a], kv[b], kv[c]])
                .collect();
            new_morphs.push(MorphSpec {
                name: key_names[ki].clone(),
                source: MorphSource::TriVerts(Arc::new(tri_verts)),
            });
        }
        // Preserve any non-body pre-existing morphs on the garment, then attach/replace body keys.
        let key_set: BTreeSet<&str> = key_names.iter().map(String::as_str).collect();
        bp.game
            .morphs
            .retain(|m| !key_set.contains(m.name.as_str()));
        bp.game.morphs.extend(new_morphs);
    }
}

/// Evaluate garment fit at weight 1 for every body morph key carried by `garment_pm`
/// (counting ONLY points / surface triangles that are not hidden by any hide mask).
///
/// Shares cached weight-1 `TriSpatialGrid`s in `body_key_grids` across garments of the same asset.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_garment_key_fit(
    body_pm: &PartMesh,
    body_w: &WeldedSkinnedMesh,
    body_rest_grid: &TriSpatialGrid,
    garment_pm: &PartMesh,
    garment_w: &WeldedSkinnedMesh,
    inner_layers: &[(String, &PartMesh, &WeldedSkinnedMesh, Vec<[usize; 3]>)],
    hidden_body_tris: &[bool],
    hidden_garment_tris: Option<&[bool]>,
    body_key_grids: &mut HashMap<String, TriSpatialGrid>,
) -> BTreeMap<String, KeyFitReport> {
    let mut out = BTreeMap::new();
    if body_pm.morph_targets.is_empty() || garment_pm.morph_targets.is_empty() {
        return out;
    }

    // Mark garment vertices whose incident triangles are ALL hidden by a covering part (e.g. hair under helmet).
    let nv_g = garment_w.rest_verts.len();
    let garment_vert_hidden: Vec<bool> = if let Some(hmask) = hidden_garment_tris {
        if hmask.iter().any(|&h| h) {
            let mut has_visible = vec![false; nv_g];
            let mut has_any = vec![false; nv_g];
            for (ti, &[a, b, c]) in garment_w.tris.iter().enumerate() {
                let oi = garment_w.orig_tri_idx[ti];
                let is_h = hmask.get(oi).copied().unwrap_or(false);
                for v in [a, b, c] {
                    has_any[v] = true;
                    if !is_h {
                        has_visible[v] = true;
                    }
                }
            }
            (0..nv_g).map(|v| has_any[v] && !has_visible[v]).collect()
        } else {
            vec![false; nv_g]
        }
    } else {
        vec![false; nv_g]
    };

    let g_rest_aabb = verts_aabb(&garment_w.rest_verts);
    let g_mt_map: HashMap<&str, &ResolvedMorphTarget> = garment_pm
        .morph_targets
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();

    for bmt in &body_pm.morph_targets {
        let Some(&gmt) = g_mt_map.get(bmt.name.as_str()) else {
            continue;
        };

        let g_v1 = welded_verts_at_morph(garment_w, gmt);
        let b_deltas = welded_deltas_at_morph(body_w, bmt);
        let b_near = moved_aabb(&body_w.rest_verts, &b_deltas, 0.05)
            .is_some_and(|ma| aabb_overlaps(&ma, &g_rest_aabb));

        // Reuse rest grid when body did not move near this garment!
        let use_rest_body_grid = !b_near && gmt.max_displacement_m < 1e-6;
        if !use_rest_body_grid && !body_key_grids.contains_key(&bmt.name) {
            let b_v1 = welded_verts_at_morph(body_w, bmt);
            body_key_grids.insert(
                bmt.name.clone(),
                TriSpatialGrid::build(&b_v1, &body_w.tris, 0.045),
            );
        }
        let b_grid: &TriSpatialGrid = if use_rest_body_grid {
            body_rest_grid
        } else {
            &body_key_grids[&bmt.name]
        };

        // Build weight-1 grids for each `over=` inner layer.
        let mut layer_grids: Vec<(&str, TriSpatialGrid)> = Vec::with_capacity(inner_layers.len());
        for (lname, lpm, lw, outer_tris) in inner_layers {
            if outer_tris.is_empty() {
                continue;
            }
            let lv1 = if let Some(lmt) = lpm.morph_targets.iter().find(|m| m.name == bmt.name) {
                welded_verts_at_morph(lw, lmt)
            } else {
                lw.rest_verts.clone()
            };
            layer_grids.push((lname.as_str(), TriSpatialGrid::build(&lv1, outer_tris, 0.045)));
        }

        let mut points_inside = 0usize;
        let mut deepest_mm = 0.0_f64;
        let mut deepest_where: Option<KeyDeepestWhere> = None;

        for (vi, &p) in g_v1.iter().enumerate() {
            if garment_vert_hidden[vi] {
                continue;
            }
            let (bti, qb, nb, _, sd_b) = b_grid.signed_distance_closed(p);
            let body_tri_hidden = body_w
                .orig_tri_idx
                .get(bti)
                .and_then(|&oi| hidden_body_tris.get(oi))
                .copied()
                .unwrap_or(false);
            let mut inside = false;
            if sd_b < -CONTACT_TOLERANCE_M && !body_tri_hidden {
                inside = true;
                let d_mm = (-sd_b) * 1000.0;
                if d_mm > deepest_mm {
                    deepest_mm = d_mm;
                    let region = body_w
                        .tri_region
                        .get(bti)
                        .cloned()
                        .unwrap_or_else(|| "torso".to_string());
                    let tri = body_w.tris[bti];
                    let bp_id = tri
                        .iter()
                        .find_map(|&vi| body_w.vert_body_point_id.get(vi).copied().flatten());
                    let bp_name = bp_id.map(|id| format!("{region}:{id}"));
                    deepest_where = Some(KeyDeepestWhere {
                        region,
                        against: "body".to_string(),
                        point_m: [round4(p.x), round4(p.y), round4(p.z)],
                        body_point_id: bp_id,
                        body_point_name: bp_name,
                    });
                }
            }
            for (lname, lgrid) in &layer_grids {
                if let Some((sd_l, _, _, _, _)) =
                    query_point_against_layer(p, qb, nb, sd_b, lgrid)
                {
                    if sd_l < -CONTACT_TOLERANCE_M {
                        inside = true;
                        let d_mm = (-sd_l) * 1000.0;
                        if d_mm > deepest_mm {
                            deepest_mm = d_mm;
                            let region = body_w
                                .tri_region
                                .get(bti)
                                .cloned()
                                .unwrap_or_else(|| "torso".to_string());
                            deepest_where = Some(KeyDeepestWhere {
                                region,
                                against: (*lname).to_string(),
                                point_m: [round4(p.x), round4(p.y), round4(p.z)],
                                body_point_id: None,
                                body_point_name: None,
                            });
                        }
                    }
                }
            }
            if inside {
                points_inside += 1;
            }
        }

        // Also check unhidden rigid garment triangle centroids & edge midpoints against unhidden
        // body triangles so coarse rigid shells (e.g. helmets with tall side-wall spans) still
        // detect mid-face ear/feature pokethroughs under shape keys.
        if !use_rest_body_grid && classify_part_stiffness(garment_pm) == "rigid" {
            for &[a, b, c] in &garment_w.tris {
                if garment_vert_hidden[a] && garment_vert_hidden[b] && garment_vert_hidden[c] {
                    continue;
                }
                let pa = g_v1[a];
                let pb = g_v1[b];
                let pc = g_v1[c];
                let samples = [
                    pa.add(pb).add(pc).scale(1.0 / 3.0),
                    pa.add(pb).scale(0.5),
                    pb.add(pc).scale(0.5),
                    pc.add(pa).scale(0.5),
                ];
                for p in samples {
                    let (bti, _, _, _, sd_b) = b_grid.signed_distance_closed(p);
                    if sd_b < -CONTACT_TOLERANCE_M {
                        let body_tri_hidden = body_w
                            .orig_tri_idx
                            .get(bti)
                            .and_then(|&oi| hidden_body_tris.get(oi))
                            .copied()
                            .unwrap_or(false);
                        if !body_tri_hidden {
                            points_inside += 1;
                            let d_mm = (-sd_b) * 1000.0;
                            if d_mm > deepest_mm {
                                deepest_mm = d_mm;
                                let region = body_w
                                    .tri_region
                                    .get(bti)
                                    .cloned()
                                    .unwrap_or_else(|| "torso".to_string());
                                let tri = body_w.tris[bti];
                                let bp_id = tri
                                    .iter()
                                    .find_map(|&vi| body_w.vert_body_point_id.get(vi).copied().flatten());
                                let bp_name = bp_id.map(|id| format!("{region}:{id}"));
                                deepest_where = Some(KeyDeepestWhere {
                                    region,
                                    against: "body".to_string(),
                                    point_m: [round4(p.x), round4(p.y), round4(p.z)],
                                    body_point_id: bp_id,
                                    body_point_name: bp_name,
                                });
                            }
                        }
                    }
                }
            }
        }

        out.insert(
            bmt.name.clone(),
            KeyFitReport {
                points_inside,
                deepest_mm: round4(deepest_mm),
                deepest_where,
            },
        );
    }

    out
}
