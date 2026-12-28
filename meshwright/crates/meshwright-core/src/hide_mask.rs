//! Slice 68 round 2 (item 1): per-triangle hide masks (`mesh.extras.hides`) for rigid/stiff
//! wearables (and any part with `hides=True` / `hides=[regions]`), covering both the body and
//! other bound parts across rest and every shape key's full weight.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::apparel_fit::{
    classify_part_stiffness, resolve_body_vert_mask, HideMaskSpec, TriSpatialGrid,
    WeldedSkinnedMesh,
};
use crate::apparel_keys::welded_verts_at_morph;
use crate::math::{Aabb, Vec3};
use crate::person::PersonReport;
use crate::rig::Skeleton;
use crate::scene::{Asset, PartMesh, Primitive, SceneMesh, SceneNode};

/// Per-part metadata extracted from `Asset` for hide-mask computation.
struct PartHideMeta {
    hide_spec: HideMaskSpec,
    wearable_mesh: Option<String>,
    over_names: Vec<String>,
}

fn collect_asset_hide_meta(
    asset: &Asset,
) -> (Option<(String, PersonReport)>, HashMap<String, PartHideMeta>) {
    let mut person_body: Option<(String, PersonReport)> = None;
    let mut meta_by_name: HashMap<String, PartHideMeta> = HashMap::new();

    fn walk(
        nodes: &[SceneNode],
        person_body: &mut Option<(String, PersonReport)>,
        meta_by_name: &mut HashMap<String, PartHideMeta>,
    ) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Primitive::Cage(ref cage) = p.primitive {
                        if let Some(ref meta) = cage.person_meta {
                            if person_body.is_none() {
                                let bname =
                                    p.name.clone().unwrap_or_else(|| "person_body".to_string());
                                *person_body = Some((bname, (**meta).clone()));
                            }
                        }
                    }
                    if let Some(ref pname) = p.name {
                        if let Some(ref am) = p.game.apparel_over {
                            meta_by_name.insert(
                                pname.clone(),
                                PartHideMeta {
                                    hide_spec: am
                                        .hide_spec
                                        .clone()
                                        .unwrap_or(HideMaskSpec::Auto),
                                    wearable_mesh: am.wearable_mesh.clone(),
                                    over_names: am.over_names.clone(),
                                },
                            );
                        }
                    }
                }
                SceneNode::Group(g) => walk(&g.children, person_body, meta_by_name),
                _ => {}
            }
        }
    }

    walk(&asset.children, &mut person_body, &mut meta_by_name);
    (person_body, meta_by_name)
}

/// True when every triangle edge in `tris` is shared by at least 2 triangles (closed shell).
fn is_mesh_closed(tris: &[[usize; 3]]) -> bool {
    if tris.is_empty() {
        return false;
    }
    let mut edge_counts: HashMap<(usize, usize), u32> = HashMap::with_capacity(tris.len() * 2);
    for &[a, b, c] in tris {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u == v {
                continue;
            }
            let key = if u < v { (u, v) } else { (v, u) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    !edge_counts.is_empty() && edge_counts.values().all(|&cnt| cnt >= 2)
}

/// Compute per-vertex smooth outward normals on a welded mesh.
fn welded_vertex_normals(verts: &[Vec3], tris: &[[usize; 3]]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; verts.len()];
    for &[a, b, c] in tris {
        let cr = verts[b].sub(verts[a]).cross(verts[c].sub(verts[a]));
        acc[a] = acc[a].add(cr);
        acc[b] = acc[b].add(cr);
        acc[c] = acc[c].add(cr);
    }
    acc.into_iter()
        .map(|n| {
            let l = n.length();
            if l > 1e-12 {
                n.scale(1.0 / l)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            }
        })
        .collect()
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
fn aabb_overlaps_pad(a: &Aabb, b: &Aabb, pad: f64) -> bool {
    a.min.x - pad <= b.max.x
        && a.max.x + pad >= b.min.x
        && a.min.y - pad <= b.max.y
        && a.max.y + pad >= b.min.y
        && a.min.z - pad <= b.max.z
        && a.max.z + pad >= b.min.z
}

#[inline]
fn point_in_aabb_pad(p: Vec3, b: &Aabb, pad: f64) -> bool {
    p.x >= b.min.x - pad
        && p.x <= b.max.x + pad
        && p.y >= b.min.y - pad
        && p.y <= b.max.y + pad
        && p.z >= b.min.z - pad
        && p.z <= b.max.z + pad
}

/// Closest point on segment `[a, b]` to `p`.
fn closest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b.sub(a);
    let l2 = ab.length_sq();
    if l2 <= 1e-12 {
        return a;
    }
    let t = (p.sub(a).dot(ab) / l2).clamp(0.0, 1.0);
    a.add(ab.scale(t))
}

/// Outward radial direction from the person's local interior axis (head center/line above neck,
/// nearest skeleton bone segment below neck) through `p`.
fn outward_radial_dir(
    p: Vec3,
    head_center_y: f64,
    head_z: f64,
    neck_y: f64,
    bone_segments: &[(Vec3, Vec3)],
    fallback_n: Vec3,
) -> Vec3 {
    let axis_pt = if p.y >= neck_y - 0.01 {
        if p.y > head_center_y {
            Vec3::new(0.0, head_center_y, head_z)
        } else {
            Vec3::new(0.0, p.y, head_z)
        }
    } else if !bone_segments.is_empty() {
        let mut best_q = bone_segments[0].0;
        let mut best_d2 = f64::INFINITY;
        for &(a, b) in bone_segments {
            let q = closest_on_segment(p, a, b);
            let d2 = p.sub(q).length_sq();
            if d2 < best_d2 {
                best_d2 = d2;
                best_q = q;
            }
        }
        best_q
    } else {
        Vec3::new(0.0, p.y, head_z)
    };
    let v = p.sub(axis_pt);
    let l = v.length();
    if l > 1e-6 {
        v.scale(1.0 / l)
    } else {
        fallback_n
    }
}

/// Check if an outward ray from `p` along `dir` demonstrates `p` sits behind `c_grid`'s inner
/// surface (or inside a closed solid shell) within `max_dist`.
fn ray_covered_by_shell(
    p: Vec3,
    dir: Vec3,
    c_grid: &TriSpatialGrid,
    c_is_closed: bool,
    max_dist: f64,
) -> bool {
    const BACK_EPS: f64 = 0.002;
    let raw_hits = c_grid.ray_hits(p.sub(dir.scale(BACK_EPS)), dir, max_dist + BACK_EPS);
    // Deduplicate hits at nearly identical distances (shared triangle edges).
    let mut hits: Vec<(f64, f64)> = Vec::new();
    for &(t, _ti, nd) in &raw_hits {
        if t < 0.0 {
            continue;
        }
        if hits.last().is_some_and(|&(prev_t, _)| (t - prev_t).abs() < 1e-4) {
            continue;
        }
        hits.push((t, nd));
    }
    if hits.is_empty() {
        return false;
    }
    if c_is_closed {
        // Odd hits => strictly inside closed solid shell.
        // Even >= 2 hits with inward-facing first hit => inside hollow cavity of thick-walled shell
        // (e.g. hollow great helm with inner + outer metal walls).
        if hits.len() % 2 == 1 {
            return true;
        }
        hits.len() >= 2 && hits[0].1 < -0.05 && hits[0].0 <= max_dist
    } else {
        // Open single-sided shell (e.g. open dome, cap, hood, breastplate):
        // an outward hit within `max_dist` means `p` sits behind the shell inside its footprint.
        hits[0].0 <= max_dist
    }
}

/// True when point `p` (with outward surface normal `n_p`) is covered by shell `c_grid`:
/// either inside `c_grid`'s closed volume, or behind its inner surface within its footprint.
#[allow(clippy::too_many_arguments)]
fn point_covered_by_shell(
    p: Vec3,
    n_p: Vec3,
    c_grid: &TriSpatialGrid,
    c_is_closed: bool,
    head_center_y: f64,
    head_z: f64,
    neck_y: f64,
    bone_segments: &[(Vec3, Vec3)],
) -> bool {
    if !point_in_aabb_pad(p, &c_grid.bounds, 0.002) {
        return false;
    }
    if c_is_closed {
        let (_, _, _, _, sd_c) = c_grid.signed_distance_closed(p);
        if sd_c <= 0.0008 {
            return true;
        }
    }
    let ray_dir = outward_radial_dir(p, head_center_y, head_z, neck_y, bone_segments, n_p);
    if ray_covered_by_shell(p, ray_dir, c_grid, c_is_closed, 0.11) {
        return true;
    }
    // Fallback along vertex outward normal when strictly inside shell's bounding box and aligned
    // with the outward radial hemisphere (helps curved crown / rim folds).
    if point_in_aabb_pad(p, &c_grid.bounds, -0.002)
        && n_p.dot(ray_dir) > 0.25
        && ray_covered_by_shell(p, n_p, c_grid, c_is_closed, 0.06)
    {
        return true;
    }
    false
}

/// Compute world-space rest bone head offset for every bone of `skel` under key `kname`,
/// given parent-space `joint_offsets` on `body_pm`.
fn world_bone_offsets_for_key(
    skel: &Skeleton,
    body_pm: &PartMesh,
    kname: &str,
) -> HashMap<String, Vec3> {
    let mut out = HashMap::new();
    let Some(local_map) = body_pm.joint_offsets.get(kname) else {
        return out;
    };
    if local_map.is_empty() {
        return out;
    }
    // `skel.bones` is in topological parent-before-child order.
    let mut by_idx: Vec<Vec3> = vec![Vec3::ZERO; skel.bones.len()];
    let name_to_idx: HashMap<&str, usize> = skel
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    for (i, b) in skel.bones.iter().enumerate() {
        let parent_off = b
            .parent
            .as_deref()
            .and_then(|pn| name_to_idx.get(pn).copied())
            .map(|pi| by_idx[pi])
            .unwrap_or(Vec3::ZERO);
        let local_off = local_map
            .get(&b.name)
            .map(|&[dx, dy, dz]| Vec3::new(dx, dy, dz))
            .unwrap_or(Vec3::ZERO);
        let world_off = parent_off.add(local_off);
        by_idx[i] = world_off;
        if world_off.length_sq() > 1e-14 {
            out.insert(b.name.clone(), world_off);
        }
    }
    out
}

/// Dominant bone name for a single-bone bound part (`follow_skin=False`), if any.
fn dominant_bone_name(pm: &PartMesh, skel: &Skeleton) -> Option<String> {
    let sd = pm.skin_data.as_ref()?;
    if sd.tri_joints.is_empty() || sd.tri_weights.is_empty() {
        return None;
    }
    let j = sd.tri_joints[0][0];
    let w = sd.tri_weights[0][0];
    let mut best_s = 0usize;
    for s in 1..4 {
        if w[s] > w[best_s] {
            best_s = s;
        }
    }
    if w[best_s] <= 0.5 {
        return None;
    }
    let bi = j[best_s] as usize;
    skel.bones.get(bi).map(|b| b.name.clone())
}

/// Compute hide masks for every covering wearable part in `scene` across rest and every body key
/// at full weight, storing the result in `scene.hide_masks`.
pub fn compute_scene_hide_masks(asset: &Asset, scene: &mut SceneMesh) {
    scene.hide_masks.clear();

    let (person_opt, meta_by_name) = collect_asset_hide_meta(asset);
    let Some((body_name, person_report)) = person_opt else {
        return;
    };
    let Some(body_idx) = scene.meshes.iter().position(|m| m.name == body_name) else {
        return;
    };
    let Some(skel_idx) = scene.meshes[body_idx]
        .skin_data
        .as_ref()
        .map(|sd| sd.skeleton_index)
    else {
        return;
    };
    let Some(skel) = scene.skeletons.get(skel_idx) else {
        return;
    };
    let nipple_name = format!("{body_name}_nipples");
    let eyes_name = format!("{body_name}_eyes");
    let mouth_parts_name = format!("{body_name}_mouth_parts");

    // Gather all bound wearable PartMesh indices on this person's skeleton.
    struct WearableEntry {
        mesh_idx: usize,
        hide_spec: HideMaskSpec,
        active_hider: bool,
        wearable_mesh: Option<String>,
        over_names: BTreeSet<String>,
        dom_bone: Option<String>,
    }

    let mut wearables: Vec<WearableEntry> = Vec::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if mi == body_idx
            || pm.name == nipple_name
            || pm.name == eyes_name
            || pm.name == mouth_parts_name
            || !pm.tri_body_point_ids.is_empty()
        {
            continue;
        }
        let Some(ref sd) = pm.skin_data else {
            continue;
        };
        if sd.skeleton_index != skel_idx {
            continue;
        }
        let meta = meta_by_name.get(&pm.name);
        let hide_spec = meta
            .map(|m| m.hide_spec.clone())
            .unwrap_or(HideMaskSpec::Auto);
        let stiffness = classify_part_stiffness(pm);
        let active_hider = match &hide_spec {
            HideMaskSpec::Disabled => false,
            HideMaskSpec::All | HideMaskSpec::Regions(_) => true,
            HideMaskSpec::Auto => matches!(stiffness, "rigid" | "stiff"),
        };
        let wearable_mesh = scene
            .wearable_meshes
            .get(&mi)
            .cloned()
            .or_else(|| meta.and_then(|m| m.wearable_mesh.clone()));
        let over_names: BTreeSet<String> = meta
            .map(|m| m.over_names.iter().cloned().collect())
            .unwrap_or_default();
        let dom_bone = dominant_bone_name(pm, skel);
        wearables.push(WearableEntry {
            mesh_idx: mi,
            hide_spec,
            active_hider,
            wearable_mesh,
            over_names,
            dom_bone,
        });
    }

    if !wearables.iter().any(|w| w.active_hider) {
        return;
    }

    // Build welded body mesh and skeleton axis geometry once.
    let body_pm = &scene.meshes[body_idx];
    let body_w = WeldedSkinnedMesh::from_part_mesh(body_pm, Some(&person_report));
    let body_aabb = verts_aabb(&body_w.rest_verts);

    let head_bone = skel.bones.iter().find(|b| b.name == "Head");
    let neck_bone = skel.bones.iter().find(|b| b.name == "Neck");
    let neck_y = neck_bone
        .map(|b| b.head.y)
        .unwrap_or(body_aabb.max.y - 0.25);
    let head_z = head_bone
        .map(|b| 0.5 * (b.head.z + b.tail.z))
        .unwrap_or(0.5 * (body_aabb.min.z + body_aabb.max.z));
    // Head dome center sits roughly midway between Head bone head and skull crown.
    let head_center_y = head_bone
        .map(|b| b.head.y + 0.45 * (body_aabb.max.y - b.head.y))
        .unwrap_or(body_aabb.max.y - 0.10);

    let bone_segments: Vec<(Vec3, Vec3)> = skel
        .bones
        .iter()
        .filter(|b| b.name != "Root" && b.head.sub(b.tail).length_sq() > 1e-8)
        .map(|b| (b.head, b.tail))
        .collect();

    // Collect key names from body morph targets.
    let key_names: Vec<String> = body_pm
        .morph_targets
        .iter()
        .map(|mt| mt.name.clone())
        .collect();

    // Precompute welded meshes for all wearables.
    let mut welded_map: HashMap<usize, WeldedSkinnedMesh> = HashMap::with_capacity(wearables.len() + 1);
    let mut aabb_map: HashMap<usize, Aabb> = HashMap::with_capacity(wearables.len() + 1);
    for w in &wearables {
        let ww = WeldedSkinnedMesh::from_part_mesh(&scene.meshes[w.mesh_idx], None);
        let ab = verts_aabb(&ww.rest_verts);
        aabb_map.insert(w.mesh_idx, ab);
        welded_map.insert(w.mesh_idx, ww);
    }
    aabb_map.insert(body_idx, body_aabb);

    // Precompute world-space bone offsets per key for single-bone rigid parts (`follow_skin=False`).
    let key_bone_offs: Vec<HashMap<String, Vec3>> = key_names
        .iter()
        .map(|kn| world_bone_offsets_for_key(skel, body_pm, kn))
        .collect();

    // Precompute body vertex positions and normals at rest and each key (lazily per key).
    let body_rest_norms = welded_vertex_normals(&body_w.rest_verts, &body_w.tris);
    let mut body_rest_grid: Option<TriSpatialGrid> = None;
    let mut body_key_verts: Vec<Option<(Vec<Vec3>, Vec<Vec3>)>> =
        (0..key_names.len()).map(|_| None).collect();

    // If the body has a separate nipples mesh (merged into the "body" glTF mesh), include it
    // as a target mesh so rigid chest wearables hide covered nipple triangles too.
    let nipple_idx = scene.meshes.iter().position(|m| m.name == nipple_name);
    let nipple_welded: Option<(WeldedSkinnedMesh, Vec<Vec3>, Aabb)> = nipple_idx.map(|ni| {
        let nw = WeldedSkinnedMesh::from_part_mesh(&scene.meshes[ni], None);
        let nn = welded_vertex_normals(&nw.rest_verts, &nw.tris);
        let na = verts_aabb(&nw.rest_verts);
        (nw, nn, na)
    });
    let dom_bone_by_mesh: HashMap<usize, String> = wearables
        .iter()
        .filter_map(|w| w.dom_bone.as_ref().map(|b| (w.mesh_idx, b.clone())))
        .collect();

    let mut hide_masks: BTreeMap<usize, Vec<(usize, Vec<usize>)>> = BTreeMap::new();

    for cov in wearables.iter().filter(|w| w.active_hider) {
        let c_mi = cov.mesh_idx;
        let c_pm = &scene.meshes[c_mi];
        let c_w = &welded_map[&c_mi];
        let c_is_closed = is_mesh_closed(&c_w.tris);
        let c_rest_aabb = aabb_map[&c_mi];
        let c_name = &c_pm.name;

        // Determine maximum possible key displacement on `C` for broad-phase AABB padding.
        let c_max_disp = c_pm
            .morph_targets
            .iter()
            .map(|m| m.max_displacement_m)
            .fold(0.0_f64, f64::max)
            .max(0.08);

        // Optional body-region restriction (`hides=["ears", "head"]`).
        let allowed_body_verts: Option<Vec<bool>> = match &cov.hide_spec {
            HideMaskSpec::Regions(regs) if !regs.is_empty() => {
                Some(resolve_body_vert_mask(&body_w, Some(skel), regs, &[]))
            }
            _ => None,
        };
        if allowed_body_verts.is_some() && body_rest_grid.is_none() {
            body_rest_grid = Some(TriSpatialGrid::build(&body_w.rest_verts, &body_w.tris, 0.04));
        }

        // Eligible target meshes `T`: body (+ nipples) + every other bound wearable not in the
        // same wearable group as `C`, and not explicitly declared `over=C`.
        let mut target_indices: Vec<usize> = vec![body_idx];
        if let (Some(ni), Some((_, _, ref na))) = (nipple_idx, &nipple_welded) {
            if aabb_overlaps_pad(&c_rest_aabb, na, c_max_disp + 0.08) {
                target_indices.push(ni);
            }
        }
        for cand in &wearables {
            if cand.mesh_idx == c_mi {
                continue;
            }
            // Same multi-part wearable group never hides itself.
            if cov.wearable_mesh.is_some() && cov.wearable_mesh == cand.wearable_mesh {
                continue;
            }
            // Outer layer declared `over=C` is outside `C` and should not be hidden by `C`.
            let cand_over_cov = cand.over_names.contains(c_name.as_str())
                || cov
                    .wearable_mesh
                    .as_deref()
                    .is_some_and(|wn| cand.over_names.contains(wn));
            if cand_over_cov {
                continue;
            }
            let t_aabb = aabb_map[&cand.mesh_idx];
            if aabb_overlaps_pad(&c_rest_aabb, &t_aabb, c_max_disp + 0.08) {
                target_indices.push(cand.mesh_idx);
            }
        }

        // Build `C`'s spatial grid at rest and lazily at each key `ki`.
        let c_rest_grid = TriSpatialGrid::build(&c_w.rest_verts, &c_w.tris, 0.04);
        let mut c_key_grids: Vec<Option<TriSpatialGrid>> =
            (0..key_names.len()).map(|_| None).collect();

        let mut cov_entries: Vec<(usize, Vec<usize>)> = Vec::new();

        for &t_mi in &target_indices {
            let is_body = t_mi == body_idx;
            let is_nipple = nipple_idx == Some(t_mi);
            let t_pm = &scene.meshes[t_mi];
            let t_w: &WeldedSkinnedMesh = if is_body {
                &body_w
            } else if is_nipple {
                &nipple_welded.as_ref().unwrap().0
            } else {
                &welded_map[&t_mi]
            };
            let n_orig_tris = t_pm.triangles.len();
            let mut hidden_orig = vec![false; n_orig_tris];

            // When `hides=[region names]` is set, restrict non-body targets to vertices whose
            // nearest rest-pose body triangle has at least one corner in the requested regions.
            let allowed_target_verts: Option<Vec<bool>> = if is_body {
                None
            } else if let (Some(ref bmask), Some(ref bgrid)) = (&allowed_body_verts, &body_rest_grid)
            {
                Some(
                    t_w.rest_verts
                        .iter()
                        .map(|&p| {
                            let (ti, _, _, _, _) = bgrid.signed_distance_closed(p);
                            if ti < body_w.tris.len() {
                                let [a, b, c] = body_w.tris[ti];
                                bmask.get(a).copied().unwrap_or(false)
                                    || bmask.get(b).copied().unwrap_or(false)
                                    || bmask.get(c).copied().unwrap_or(false)
                            } else {
                                false
                            }
                        })
                        .collect(),
                )
            } else {
                None
            };

            let t_rest_norms_owned: Option<Vec<Vec3>> = if is_body || is_nipple {
                None
            } else {
                Some(welded_vertex_normals(&t_w.rest_verts, &t_w.tris))
            };
            let t_rest_norms: &[Vec3] = if is_body {
                &body_rest_norms
            } else if is_nipple {
                &nipple_welded.as_ref().unwrap().1
            } else {
                t_rest_norms_owned.as_deref().unwrap()
            };

            // Evaluate rest state (`None`) + every key at full weight (`Some(ki)`).
            let mut eval_state = |c_grid: &TriSpatialGrid, t_verts: &[Vec3], t_norms: &[Vec3]| {
                let nv = t_verts.len();
                let mut vert_cov = vec![false; nv];
                for vi in 0..nv {
                    if is_body {
                        if let Some(ref mask) = allowed_body_verts {
                            if !mask.get(vi).copied().unwrap_or(false) {
                                continue;
                            }
                        }
                    } else if let Some(ref mask) = allowed_target_verts {
                        if !mask.get(vi).copied().unwrap_or(false) {
                            continue;
                        }
                    }
                    vert_cov[vi] = point_covered_by_shell(
                        t_verts[vi],
                        t_norms[vi],
                        c_grid,
                        c_is_closed,
                        head_center_y,
                        head_z,
                        neck_y,
                        &bone_segments,
                    );
                }
                for (ti, &[a, b, c]) in t_w.tris.iter().enumerate() {
                    if vert_cov[a] && vert_cov[b] && vert_cov[c] {
                        let oi = t_w.orig_tri_idx[ti];
                        if oi < n_orig_tris {
                            hidden_orig[oi] = true;
                        }
                    }
                }
            };

            // 1. Rest pose.
            eval_state(&c_rest_grid, &t_w.rest_verts, t_rest_norms);

            // 2. Every body key at weight 1.
            let t_dom_bone = dom_bone_by_mesh.get(&t_mi).map(|s| s.as_str());
            for (ki, kname) in key_names.iter().enumerate() {
                let c_mt = c_pm.morph_targets.iter().find(|m| m.name == *kname);
                let c_bone_off = if c_mt.is_none() {
                    cov.dom_bone
                        .as_deref()
                        .and_then(|bn| key_bone_offs[ki].get(bn).copied())
                } else {
                    None
                };
                let t_mt = t_pm.morph_targets.iter().find(|m| m.name == *kname);
                let t_bone_off = if !is_body && t_mt.is_none() {
                    t_dom_bone.and_then(|bn| key_bone_offs[ki].get(bn).copied())
                } else {
                    None
                };

                let c_moved = c_mt.is_some_and(|m| m.max_displacement_m > 1e-6)
                    || c_bone_off.is_some_and(|o| o.length_sq() > 1e-12);
                let t_moved = t_mt.is_some_and(|m| m.max_displacement_m > 1e-6)
                    || t_bone_off.is_some_and(|o| o.length_sq() > 1e-12);
                if !c_moved && !t_moved {
                    continue;
                }

                // Lazily build `C`'s weight-1 grid for key `ki`.
                if c_moved && c_key_grids[ki].is_none() {
                    let c_v1: Vec<Vec3> = if let Some(mt) = c_mt {
                        welded_verts_at_morph(c_w, mt)
                    } else if let Some(off) = c_bone_off {
                        c_w.rest_verts.iter().map(|&v| v.add(off)).collect()
                    } else {
                        c_w.rest_verts.clone()
                    };
                    c_key_grids[ki] = Some(TriSpatialGrid::build(&c_v1, &c_w.tris, 0.04));
                }
                let c_grid_k: &TriSpatialGrid = if c_moved {
                    c_key_grids[ki].as_ref().unwrap()
                } else {
                    &c_rest_grid
                };

                if is_body {
                    if t_moved {
                        if body_key_verts[ki].is_none() {
                            let bv1 = welded_verts_at_morph(&body_w, t_mt.unwrap());
                            let bn1 = welded_vertex_normals(&bv1, &body_w.tris);
                            body_key_verts[ki] = Some((bv1, bn1));
                        }
                        let (ref bv1, ref bn1) = body_key_verts[ki].as_ref().unwrap();
                        eval_state(c_grid_k, bv1, bn1);
                    } else {
                        eval_state(c_grid_k, &body_w.rest_verts, &body_rest_norms);
                    }
                } else if let Some(mt) = t_mt {
                    if mt.max_displacement_m > 1e-6 {
                        let tv1 = welded_verts_at_morph(t_w, mt);
                        let tn1 = welded_vertex_normals(&tv1, &t_w.tris);
                        eval_state(c_grid_k, &tv1, &tn1);
                    } else {
                        eval_state(c_grid_k, &t_w.rest_verts, t_rest_norms);
                    }
                } else if let Some(off) = t_bone_off {
                    let tv1: Vec<Vec3> = t_w.rest_verts.iter().map(|&v| v.add(off)).collect();
                    eval_state(c_grid_k, &tv1, t_rest_norms);
                } else {
                    eval_state(c_grid_k, &t_w.rest_verts, t_rest_norms);
                }
            }

            let hidden_list: Vec<usize> = hidden_orig
                .iter()
                .enumerate()
                .filter_map(|(i, &h)| if h { Some(i) } else { None })
                .collect();
            if !hidden_list.is_empty() {
                cov_entries.push((t_mi, hidden_list));
            }
        }

        if !cov_entries.is_empty() {
            hide_masks.insert(c_mi, cov_entries);
        }
    }

    scene.hide_masks = hide_masks;
}

/// Build a boolean mask over `scene.meshes[target_mesh_idx].triangles` marking every triangle
/// hidden by any covering part in `scene.hide_masks`.
pub(crate) fn hidden_tri_mask_for_mesh(scene: &SceneMesh, target_mesh_idx: usize) -> Vec<bool> {
    let n = scene
        .meshes
        .get(target_mesh_idx)
        .map_or(0, |m| m.triangles.len());
    let mut mask = vec![false; n];
    for entries in scene.hide_masks.values() {
        for (t_mi, tris) in entries {
            if *t_mi == target_mesh_idx {
                for &ti in tris {
                    if ti < n {
                        mask[ti] = true;
                    }
                }
            }
        }
    }
    mask
}

/// Count total unique `(target_mesh_idx, tri_idx)` triangles hidden by `covering_mesh_idx`.
pub(crate) fn hidden_triangle_count_for_part(scene: &SceneMesh, covering_mesh_idx: usize) -> usize {
    scene
        .hide_masks
        .get(&covering_mesh_idx)
        .map(|entries| entries.iter().map(|(_, ts)| ts.len()).sum())
        .unwrap_or(0)
}
