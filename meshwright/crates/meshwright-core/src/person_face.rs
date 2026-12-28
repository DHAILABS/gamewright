//! Anatomical face landmarks on `mw.person` body surfaces (slice 69).
//!
//! Every landmark is placed purely by anatomical position on the outer surface (joints,
//! region membership, normals, and topology-independent area-weighted spatial concavity),
//! with zero hardcoded cage or surface vertex indices so landmarks survive F1's eye-pocket
//! and mouth-cavity re-topology.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::math::Vec3;
use crate::person_data::PersonBodyData;
use crate::person_rules::{is_fine_face_region, RegionDial};

/// Canonical 39 face landmark names (7 midline + 16 bilateral `_l`/`_r` pairs),
/// named so F1 can adopt them directly as canonical face-map anchors.
pub const FACE_LANDMARK_NAMES: &[&str] = &[
    "forehead_top",
    "brow_inner_l",
    "brow_inner_r",
    "brow_mid_l",
    "brow_mid_r",
    "brow_outer_l",
    "brow_outer_r",
    "eye_inner_l",
    "eye_inner_r",
    "eye_outer_l",
    "eye_outer_r",
    "eye_upper_lid_l",
    "eye_upper_lid_r",
    "eye_lower_lid_l",
    "eye_lower_lid_r",
    "cheekbone_l",
    "cheekbone_r",
    "nose_root",
    "nose_bridge",
    "nose_tip",
    "nose_wing_l",
    "nose_wing_r",
    "nostril_l",
    "nostril_r",
    "lip_upper",
    "lip_lower",
    "mouth_corner_l",
    "mouth_corner_r",
    "chin",
    "jaw_angle_l",
    "jaw_angle_r",
    "ear_top_l",
    "ear_top_r",
    "ear_tip_l",
    "ear_tip_r",
    "ear_lobe_l",
    "ear_lobe_r",
    "ear_root_l",
    "ear_root_r",
];

/// Bilateral landmark pairs `(base_name, left_key, right_key)`.
pub const BILATERAL_LANDMARK_PAIRS: &[(&str, &str, &str)] = &[
    ("brow_inner", "brow_inner_l", "brow_inner_r"),
    ("brow_mid", "brow_mid_l", "brow_mid_r"),
    ("brow_outer", "brow_outer_l", "brow_outer_r"),
    ("eye_inner", "eye_inner_l", "eye_inner_r"),
    ("eye_outer", "eye_outer_l", "eye_outer_r"),
    ("eye_upper_lid", "eye_upper_lid_l", "eye_upper_lid_r"),
    ("eye_lower_lid", "eye_lower_lid_l", "eye_lower_lid_r"),
    ("cheekbone", "cheekbone_l", "cheekbone_r"),
    ("nose_wing", "nose_wing_l", "nose_wing_r"),
    ("nostril", "nostril_l", "nostril_r"),
    ("mouth_corner", "mouth_corner_l", "mouth_corner_r"),
    ("jaw_angle", "jaw_angle_l", "jaw_angle_r"),
    ("ear_top", "ear_top_l", "ear_top_r"),
    ("ear_tip", "ear_tip_l", "ear_tip_r"),
    ("ear_lobe", "ear_lobe_l", "ear_lobe_r"),
    ("ear_root", "ear_root_l", "ear_root_r"),
];

/// One anatomical face landmark on the body surface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceLandmark {
    /// World position on the body surface (metres).
    pub point: Vec3,
    /// Shared canonical `_BODY_POINT` ID of this surface vertex.
    pub body_point: u32,
}

#[inline]
fn canon_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Propagate cage `point_region` labels through `levels` Catmull-Clark steps in exact
/// `[old_verts, edge_verts, face_verts]` order.
fn propagate_surface_regions(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    n_surf: usize,
    levels: usize,
    data: &PersonBodyData,
) -> Vec<u8> {
    let find_reg = |name: &str| -> u8 {
        data.region_names
            .iter()
            .position(|r| r == name)
            .unwrap_or(0) as u8
    };
    let r_head = find_reg("head");
    let r_torso = find_reg("torso");

    let ht = crate::person_head::head_topo();
    let mut cur_reg: Vec<u8> = (0..cage_nv)
        .map(|i| {
            if i < ht.point_region.len() {
                ht.point_region[i]
            } else {
                r_torso
            }
        })
        .collect();
    let mut cur_faces: Vec<Vec<usize>> = cage_faces.to_vec();

    for _ in 0..levels {
        let nv = cur_reg.len();
        let mut edge_to_id: HashMap<(usize, usize), usize> =
            HashMap::with_capacity(cur_faces.len() * 4);
        let mut edge_regs: Vec<u8> = Vec::with_capacity(cur_faces.len() * 2);

        for f in &cur_faces {
            let m = f.len();
            for k in 0..m {
                let a = f[k];
                let b = f[(k + 1) % m];
                let ek = canon_edge(a, b);
                edge_to_id.entry(ek).or_insert_with(|| {
                    let id = edge_regs.len();
                    let ra = cur_reg[a];
                    let rb = cur_reg[b];
                    let er = if ra == rb {
                        ra
                    } else if ra != r_head {
                        ra
                    } else {
                        rb
                    };
                    edge_regs.push(er);
                    id
                });
            }
        }

        let edge_base = nv;
        let face_base = nv + edge_regs.len();
        let mut face_regs: Vec<u8> = Vec::with_capacity(cur_faces.len());
        let mut next_faces: Vec<Vec<usize>> = Vec::with_capacity(cur_faces.len() * 4);

        for (fi, f) in cur_faces.iter().enumerate() {
            let m = f.len();
            let mut non_head_counts: [(u8, usize); 8] = [(0, 0); 8];
            let mut nh_len = 0usize;
            let mut nh_total = 0usize;
            for &v in f {
                let rv = cur_reg[v];
                if rv != r_head {
                    nh_total += 1;
                    if let Some(slot) = non_head_counts[..nh_len].iter_mut().find(|x| x.0 == rv) {
                        slot.1 += 1;
                    } else if nh_len < 8 {
                        non_head_counts[nh_len] = (rv, 1);
                        nh_len += 1;
                    }
                }
            }
            let fr = if nh_total >= m.div_ceil(2) && nh_len > 0 {
                non_head_counts[..nh_len]
                    .iter()
                    .max_by_key(|x| x.1)
                    .map(|x| x.0)
                    .unwrap_or(r_head)
            } else {
                r_head
            };
            face_regs.push(fr);

            let fv = face_base + fi;
            for k in 0..m {
                let v = f[k];
                let v_next = f[(k + 1) % m];
                let v_prev = f[(k + m - 1) % m];
                let e_next = edge_base + edge_to_id[&canon_edge(v, v_next)];
                let e_prev = edge_base + edge_to_id[&canon_edge(v_prev, v)];
                next_faces.push(vec![v, e_next, fv, e_prev]);
            }
        }

        cur_reg.extend_from_slice(&edge_regs);
        cur_reg.extend_from_slice(&face_regs);
        cur_faces = next_faces;
    }

    if cur_reg.len() < n_surf {
        cur_reg.resize(n_surf, r_torso);
    } else if cur_reg.len() > n_surf {
        cur_reg.truncate(n_surf);
    }
    cur_reg
}

/// Compute vertex normals, vertex dual areas, adjacency lists, and the largest connected
/// component mask (outer skin, excluding any disconnected interior mouth shell).
fn mesh_geom(verts: &[Vec3], faces: &[Vec<usize>]) -> (Vec<Vec3>, Vec<f64>, Vec<Vec<usize>>, Vec<bool>) {
    let n = verts.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut norms = vec![Vec3::ZERO; n];
    let mut areas = vec![0.0_f64; n];

    for f in faces {
        let m = f.len();
        if m < 3 {
            continue;
        }
        let p0 = verts[f[0]];
        for k in 1..(m - 1) {
            let a = f[0];
            let b = f[k];
            let c = f[k + 1];
            let cr = verts[b].sub(p0).cross(verts[c].sub(p0));
            let tri_share = cr.length() / 6.0;
            norms[a] = norms[a].add(cr);
            norms[b] = norms[b].add(cr);
            norms[c] = norms[c].add(cr);
            areas[a] += tri_share;
            areas[b] += tri_share;
            areas[c] += tri_share;
        }
        for k in 0..m {
            let a = f[k];
            let b = f[(k + 1) % m];
            if a != b {
                if !adj[a].contains(&b) {
                    adj[a].push(b);
                }
                if !adj[b].contains(&a) {
                    adj[b].push(a);
                }
            }
        }
    }

    for n_v in &mut norms {
        let l = n_v.length();
        if l > 1e-12 {
            *n_v = n_v.scale(1.0 / l);
        }
    }

    // Largest connected component (index-free; excludes disconnected inner-mouth balloon today
    // and is a no-op once F1 makes the body a single watertight manifold).
    let mut visited = vec![false; n];
    let mut best_comp: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        visited[start] = true;
        stack.push(start);
        while let Some(u) = stack.pop() {
            comp.push(u);
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        if comp.len() > best_comp.len() {
            best_comp = comp;
        }
    }
    let mut main_comp = vec![false; n];
    for u in best_comp {
        main_comp[u] = true;
    }

    (norms, areas, adj, main_comp)
}

/// Topology-independent, area-weighted 3D Gaussian concavity on `subset`:
/// `dot(p_smooth - p, n) > 0` indicates a concave pocket/crease; `< 0` indicates a convex ridge.
fn spatial_concavity(
    verts: &[Vec3],
    norms: &[Vec3],
    areas: &[f64],
    subset: &[usize],
    sigma: f64,
) -> HashMap<usize, f64> {
    let cell = (2.0 * sigma).max(1e-5);
    let inv_c = 1.0 / cell;
    let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(subset.len());
    for &i in subset {
        let p = verts[i];
        let key = (
            (p.x * inv_c).floor() as i32,
            (p.y * inv_c).floor() as i32,
            (p.z * inv_c).floor() as i32,
        );
        grid.entry(key).or_default().push(i);
    }
    let r2_max = (2.5 * sigma) * (2.5 * sigma);
    let inv_2s2 = 1.0 / (2.0 * sigma * sigma).max(1e-12);
    let mut conc = HashMap::with_capacity(subset.len());

    for &i in subset {
        let p = verts[i];
        let gx = (p.x * inv_c).floor() as i32;
        let gy = (p.y * inv_c).floor() as i32;
        let gz = (p.z * inv_c).floor() as i32;
        let mut wsum = 0.0_f64;
        let mut sm = Vec3::ZERO;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = grid.get(&(gx + dx, gy + dy, gz + dz)) {
                        for &j in bucket {
                            let q = verts[j];
                            let d2 = q.sub(p).length_sq();
                            if d2 <= r2_max {
                                let w = areas[j] * (-d2 * inv_2s2).exp();
                                wsum += w;
                                sm = sm.add(q.scale(w));
                            }
                        }
                    }
                }
            }
        }
        let c = if wsum > 1e-18 {
            sm.scale(1.0 / wsum).sub(p).dot(norms[i])
        } else {
            0.0
        };
        conc.insert(i, c);
    }
    conc
}

fn pair_symmetrize(p_l: Vec3, p_r: Vec3, tol: f64) -> (Vec3, Vec3) {
    let mir_r = Vec3::new(-p_r.x, p_r.y, p_r.z);
    if p_l.sub(mir_r).length() <= tol {
        let avg = p_l.add(mir_r).scale(0.5);
        (avg, Vec3::new(-avg.x, avg.y, avg.z))
    } else {
        (p_l, p_r)
    }
}

fn argmin_by<F: Fn(usize) -> f64>(cands: &[usize], score: F) -> usize {
    let mut best_i = cands[0];
    let mut best_v = score(best_i);
    for &i in &cands[1..] {
        let v = score(i);
        if v < best_v {
            best_v = v;
            best_i = i;
        }
    }
    best_i
}

fn argmax_by<F: Fn(usize) -> f64>(cands: &[usize], score: F) -> usize {
    let mut best_i = cands[0];
    let mut best_v = score(best_i);
    for &i in &cands[1..] {
        let v = score(i);
        if v > best_v {
            best_v = v;
            best_i = i;
        }
    }
    best_i
}

/// Find all 39 anatomical face landmarks on the subdivided outer body surface.
///
/// Uses only joints (`neck`, `l-eye`, `r-eye`), region membership (`head`, `nose`, `mouth`,
/// `ear_l`, `ear_r`), surface normals, and area-weighted spatial concavity — zero hardcoded
/// cage or surface vertex indices.
pub fn find_face_landmarks(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    sv: &[Vec3],
    sf: &[Vec<usize>],
    body_point_ids: &[u32],
    joints: &HashMap<String, Vec3>,
    levels: usize,
    data: &PersonBodyData,
) -> BTreeMap<String, FaceLandmark> {
    let mut out = BTreeMap::new();
    if sv.is_empty() || sf.is_empty() || body_point_ids.len() != sv.len() {
        return out;
    }

    let find_reg = |name: &str| -> u8 {
        data.region_names
            .iter()
            .position(|r| r == name)
            .unwrap_or(0) as u8
    };
    let r_head = find_reg("head");
    let r_nose = find_reg("nose");
    let r_mouth = find_reg("mouth");
    let r_ear_l = find_reg("ear_l");
    let r_ear_r = find_reg("ear_r");

    let (norms, areas, adj, main_comp) = mesh_geom(sv, sf);
    let sreg = propagate_surface_regions(cage_nv, cage_faces, sv.len(), levels, data);

    let nk = joints.get("neck").copied().unwrap_or(Vec3::ZERO);
    let le_j = joints
        .get("l-eye")
        .copied()
        .unwrap_or(Vec3::new(0.03, nk.y + 0.14, 0.10));
    let re_j = joints
        .get("r-eye")
        .copied()
        .unwrap_or(Vec3::new(-0.03, nk.y + 0.14, 0.10));
    let ipd_vec = le_j.sub(re_j);
    let ipd_j = ipd_vec.length().max(0.03);
    let ex = ipd_vec.scale(1.0 / ipd_j);
    let up_w = Vec3::new(0.0, 1.0, 0.0);
    let ey_raw = up_w.sub(ex.scale(up_w.dot(ex)));
    let ey = if ey_raw.length() > 1e-9 {
        ey_raw.normalize()
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let ez = ex.cross(ey).normalize();

    // Exclude deep interior eye-socket & mouth-cavity vertices (vertices that have zero incident
    // outer Skin/Ear faces) so eye-rim and lip landmarks always land on the visible outer skin!
    // Also record `is_eye_rim` (vertices touching BOTH outer Skin and EyeSocket = true lid margin)
    // so open F1 eye sockets anchor `eye_cen` directly to the palpebral fissure rather than the brow crease.
    let surf_zones = crate::person_head::classify_surface_face_zones(cage_nv, cage_faces, sf, levels);
    let mouth_int = crate::person_head::mouth_interior_vertex_mask(cage_nv, cage_faces, sv.len(), levels);
    let mut is_outer_skin = vec![false; sv.len()];
    let mut touches_eye_socket = vec![false; sv.len()];
    let mut touches_ear = vec![false; sv.len()];
    let mut touches_skin = vec![false; sv.len()];
    for (fi, f) in sf.iter().enumerate() {
        let z = surf_zones
            .get(fi)
            .copied()
            .unwrap_or(crate::person_head::FaceZone::Skin);
        match z {
            crate::person_head::FaceZone::Skin => {
                for &vi in f {
                    if vi < is_outer_skin.len() {
                        if !mouth_int[vi] {
                            is_outer_skin[vi] = true;
                        }
                        touches_skin[vi] = true;
                    }
                }
            }
            crate::person_head::FaceZone::Ear => {
                for &vi in f {
                    if vi < is_outer_skin.len() {
                        is_outer_skin[vi] = true;
                        touches_ear[vi] = true;
                    }
                }
            }
            crate::person_head::FaceZone::EyeSocket => {
                for &vi in f {
                    if vi < touches_eye_socket.len() {
                        touches_eye_socket[vi] = true;
                    }
                }
            }
            crate::person_head::FaceZone::MouthCavity => {}
        }
    }
    let is_eye_rim: Vec<bool> = (0..sv.len())
        .map(|i| is_outer_skin[i] && touches_eye_socket[i])
        .collect();
    let is_ear_interior: Vec<bool> = (0..sv.len())
        .map(|i| touches_ear[i] && !touches_skin[i])
        .collect();
    // Exact topological ring distance from `EAR_LOOP` (`Skin`/`Ear` seam) inside `FaceZone::Ear`,
    // so `ear_root` always lands on the anterior `sulcus` ring (`dist == 1 << levels`) across all
    // body presets and L1/L2 detail levels!
    let mut ear_ring_dist = vec![u32::MAX; sv.len()];
    if touches_ear.iter().any(|&b| b) {
        let mut queue = std::collections::VecDeque::new();
        for i in 0..sv.len() {
            if touches_ear[i] && touches_skin[i] {
                ear_ring_dist[i] = 0;
                queue.push_back(i);
            }
        }
        while let Some(u) = queue.pop_front() {
            let nd = ear_ring_dist[u] + 1;
            for &nb in &adj[u] {
                if touches_ear[nb] && ear_ring_dist[nb] == u32::MAX {
                    ear_ring_dist[nb] = nd;
                    queue.push_back(nb);
                }
            }
        }
    }
    let sulcus_ring_dist = (1u32 << levels).max(1);

    let is_head_reg = |r: u8| r == r_head || r == r_nose || r == r_mouth || r == r_ear_l || r == r_ear_r;
    let head_pts: Vec<usize> = (0..sv.len())
        .filter(|&i| main_comp[i] && is_outer_skin[i] && is_head_reg(sreg[i]) && sv[i].y >= nk.y - 0.015)
        .collect();
    if head_pts.is_empty() {
        return out;
    }
    let head_set: HashSet<usize> = head_pts.iter().copied().collect();

    let orig = Vec3::new(0.5 * (le_j.x + re_j.x), nk.y, nk.z);
    let n = sv.len();
    let mut qx = vec![0.0_f64; n];
    let mut qy = vec![0.0_f64; n];
    let mut qz = vec![0.0_f64; n];
    let mut nx = vec![0.0_f64; n];
    let mut ny = vec![0.0_f64; n];
    let mut nz = vec![0.0_f64; n];
    let mut crown_y = f64::NEG_INFINITY;
    for &i in &head_pts {
        let d = sv[i].sub(orig);
        qx[i] = d.dot(ex);
        qy[i] = d.dot(ey);
        qz[i] = d.dot(ez);
        nx[i] = norms[i].dot(ex);
        ny[i] = norms[i].dot(ey);
        nz[i] = norms[i].dot(ez);
        if qy[i] > crown_y {
            crown_y = qy[i];
        }
    }

    let nose_pts: Vec<usize> = head_pts.iter().copied().filter(|&i| sreg[i] == r_nose).collect();
    let mouth_pts: Vec<usize> = head_pts.iter().copied().filter(|&i| sreg[i] == r_mouth).collect();
    let nose_pool = if nose_pts.is_empty() { &head_pts } else { &nose_pts };
    let mouth_pool = if mouth_pts.is_empty() { &head_pts } else { &mouth_pts };

    let mc_y = mouth_pool.iter().map(|&i| qy[i]).sum::<f64>() / (mouth_pool.len() as f64);
    let mc_z = mouth_pool.iter().map(|&i| qz[i]).sum::<f64>() / (mouth_pool.len() as f64);
    let eye_j_qy = (0.5 * (le_j.y + re_j.y) - orig.y).max(mc_y + 0.04);
    // Include forward midline points between mouth and eyes so bodies whose lower nose tip
    // lies outside `r_nose` still place `nose_tip` on the true tip.
    let mut nose_tip_cands: Vec<usize> = nose_pool.to_vec();
    for &i in &head_pts {
        if qx[i].abs() < 0.014
            && qy[i] > mc_y + 0.012
            && qy[i] < eye_j_qy - 0.008
            && qz[i] > mc_z - 0.02
            && nz[i] > 0.30
        {
            nose_tip_cands.push(i);
        }
    }
    let nose_tip_i = argmax_by(&nose_tip_cands, |i| qz[i] - 0.9 * qx[i].abs());
    let nt_y = qy[nose_tip_i];
    let nt_z = qz[nose_tip_i];
    let fh = (crown_y - mc_y).max(0.08);

    let conc_fine = spatial_concavity(sv, &norms, &areas, &head_pts, 0.036 * fh);
    let conc_med = spatial_concavity(sv, &norms, &areas, &head_pts, 0.085 * fh);
    let cf_at = |i: usize| *conc_fine.get(&i).unwrap_or(&0.0);
    let cm_at = |i: usize| *conc_med.get(&i).unwrap_or(&0.0);

    let mut lm_idx: BTreeMap<&'static str, usize> = BTreeMap::new();
    lm_idx.insert("nose_tip", nose_tip_i);

    // 1. Eyes: on F1 open eye sockets, use the exact centroid of the eye-socket rim loop
    //    (`is_eye_rim`, vertices shared by outer Skin and EyeSocket = true palpebral fissure).
    //    Fall back to spatial concavity centroid if no socket rim exists.
    let half_ipd = 0.5 * ipd_j;
    let cap_f = 0.012 * fh;
    let cap_m = 0.022 * fh;
    let mut raw_eye = [Vec3::ZERO; 2];
    for (si, sgn) in [1.0_f64, -1.0_f64].into_iter().enumerate() {
        let rim_pts: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| is_eye_rim[i] && sgn * qx[i] > 0.0)
            .collect();
        if rim_pts.len() >= 4 {
            let mut xmin = f64::INFINITY;
            let mut xmax = f64::NEG_INFINITY;
            let mut ymin = f64::INFINITY;
            let mut ymax = f64::NEG_INFINITY;
            let mut z_sum = 0.0;
            for &i in &rim_pts {
                xmin = xmin.min(qx[i]);
                xmax = xmax.max(qx[i]);
                ymin = ymin.min(qy[i]);
                ymax = ymax.max(qy[i]);
                z_sum += qz[i];
            }
            raw_eye[si] = Vec3::new(
                0.5 * (xmin + xmax),
                0.5 * (ymin + ymax),
                z_sum / (rim_pts.len() as f64),
            );
            continue;
        }
        let cands: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                nz[i] > 0.35
                    && sgn * qx[i] > 0.78 * half_ipd
                    && sgn * qx[i] < 1.48 * half_ipd
                    && qy[i] > nt_y + 0.07 * fh
                    && qy[i] < nt_y + 0.34 * fh
                    && qz[i] > mc_z - 0.25 * fh
            })
            .collect();
        let mut w_sum = 0.0_f64;
        let mut c = Vec3::ZERO;
        for &i in &cands {
            let cf_c = cf_at(i).clamp(0.0, cap_f) / cap_f;
            let cm_c = cm_at(i).clamp(0.0, cap_m) / cap_m;
            let c_val = 0.55 * cf_c + 0.45 * cm_c;
            if c_val > 0.05 {
                let gx = (-0.5 * ((sgn * qx[i] - 1.12 * half_ipd) / (0.28 * half_ipd)).powi(2)).exp();
                let w = areas[i] * c_val.powf(1.5) * gx;
                w_sum += w;
                c = c.add(Vec3::new(qx[i], qy[i], qz[i]).scale(w));
            }
        }
        let mut cen = if w_sum > 1e-18 {
            c.scale(1.0 / w_sum)
        } else {
            Vec3::new(sgn * 1.10 * half_ipd, nt_y + 0.19 * fh, nt_z - 0.15 * fh)
        };
        // Second refinement pass strictly inside local aperture using fine concavity.
        let mut w_sum2 = 0.0_f64;
        let mut c2 = Vec3::ZERO;
        for &i in &cands {
            let dx = (qx[i] - cen.x) / (0.42 * half_ipd);
            let dy = (qy[i] - cen.y) / (0.24 * half_ipd);
            let r2 = dx * dx + dy * dy;
            if r2 <= 1.0 {
                let cf_c = cf_at(i).clamp(0.0, cap_f) / cap_f;
                if cf_c > 0.05 {
                    let w = areas[i] * cf_c.powf(1.5) * (-0.5 * r2).exp();
                    w_sum2 += w;
                    c2 = c2.add(Vec3::new(qx[i], qy[i], qz[i]).scale(w));
                }
            }
        }
        if w_sum2 > 1e-18 {
            cen = c2.scale(1.0 / w_sum2);
        }
        raw_eye[si] = cen;
    }

    let (ec_l, ec_r) = pair_symmetrize(raw_eye[0], raw_eye[1], 0.25 * ipd_j);
    let eye_cen = [ec_l, ec_r];
    let rx = 0.44 * half_ipd;
    let ry = 0.19 * half_ipd;

    let eye_keys = [
        ("eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l"),
        ("eye_inner_r", "eye_outer_r", "eye_upper_lid_r", "eye_lower_lid_r"),
    ];
    for (si, sgn) in [1.0_f64, -1.0_f64].into_iter().enumerate() {
        let cen = eye_cen[si];
        let rim_pts: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| is_eye_rim[i] && sgn * qx[i] > 0.0)
            .collect();
        if rim_pts.len() >= 4 {
            lm_idx.insert(
                eye_keys[si].0,
                argmin_by(&rim_pts, |i| sgn * qx[i] + 0.35 * (qy[i] - cen.y).abs()),
            );
            lm_idx.insert(
                eye_keys[si].1,
                argmax_by(&rim_pts, |i| sgn * qx[i] - 0.35 * (qy[i] - cen.y).abs()),
            );
            lm_idx.insert(
                eye_keys[si].2,
                argmax_by(&rim_pts, |i| qy[i] - 0.45 * (qx[i] - cen.x).abs()),
            );
            lm_idx.insert(
                eye_keys[si].3,
                argmin_by(&rim_pts, |i| qy[i] + 0.45 * (qx[i] - cen.x).abs()),
            );
            continue;
        }
        let eye_win: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| nz[i] > 0.20 && (qx[i] - cen.x).abs() < 1.8 * rx && (qy[i] - cen.y).abs() < 2.6 * ry)
            .collect();
        let ew = if eye_win.is_empty() { &head_pts } else { &eye_win };
        let max_ec = ew.iter().map(|&i| cf_at(i)).fold(0.0_f64, f64::max);
        let rim_win: Vec<usize> = ew
            .iter()
            .copied()
            .filter(|&i| cf_at(i) <= (0.35 * max_ec).max(0.0002))
            .collect();
        let rw = if rim_win.len() >= 8 { &rim_win } else { ew };

        let tx_in = cen.x - sgn * (1.02 * rx);
        lm_idx.insert(
            eye_keys[si].0,
            argmin_by(ew, |i| (qx[i] - tx_in).powi(2) + 2.2 * (qy[i] - cen.y).powi(2)),
        );
        let tx_out = cen.x + sgn * (1.02 * rx);
        lm_idx.insert(
            eye_keys[si].1,
            argmin_by(ew, |i| (qx[i] - tx_out).powi(2) + 2.2 * (qy[i] - cen.y).powi(2)),
        );
        let ty_up = cen.y + 1.15 * ry;
        let up_win: Vec<usize> = rw.iter().copied().filter(|&i| qy[i] > cen.y + 0.30 * ry).collect();
        let uw = if up_win.is_empty() { rw } else { &up_win };
        lm_idx.insert(
            eye_keys[si].2,
            argmin_by(uw, |i| 1.8 * (qx[i] - cen.x).powi(2) + (qy[i] - ty_up).powi(2)),
        );
        let ty_lo = cen.y - 1.10 * ry;
        let lo_win: Vec<usize> = rw.iter().copied().filter(|&i| qy[i] < cen.y - 0.30 * ry).collect();
        let lw = if lo_win.is_empty() { rw } else { &lo_win };
        lm_idx.insert(
            eye_keys[si].3,
            argmin_by(lw, |i| 1.8 * (qx[i] - cen.x).powi(2) + (qy[i] - ty_lo).powi(2)),
        );
    }

    let eye_y_avg = 0.5 * (eye_cen[0].y + eye_cen[1].y);
    let eye_up_avg = eye_y_avg + 1.15 * ry;
    let eye_lo_avg = eye_y_avg - 1.10 * ry;

    // 2. Nose root (nasion) & nose bridge (rhinion) on midline.
    let mut mid_band: Vec<usize> = head_pts
        .iter()
        .copied()
        .filter(|&i| qx[i].abs() < 0.025 * fh && nz[i] > 0.30)
        .collect();
    if mid_band.len() < 10 {
        mid_band = head_pts
            .iter()
            .copied()
            .filter(|&i| qx[i].abs() < 0.045 * fh && nz[i] > 0.25)
            .collect();
    }
    let mb = if mid_band.is_empty() { &head_pts } else { &mid_band };
    let mut root_cands: Vec<usize> = mb
        .iter()
        .copied()
        .filter(|&i| qy[i] >= eye_lo_avg - 0.03 * fh && qy[i] <= eye_up_avg + 0.07 * fh)
        .collect();
    if root_cands.is_empty() {
        root_cands = mb
            .iter()
            .copied()
            .filter(|&i| qy[i] > nt_y && qy[i] < eye_up_avg + 0.12 * fh)
            .collect();
    }
    let rc = if root_cands.is_empty() { mb } else { &root_cands };
    let nose_root_i = argmin_by(rc, |i| qz[i] + 0.8 * qx[i].abs() + 0.15 * (qy[i] - eye_y_avg).abs());
    let nr_y = qy[nose_root_i];
    lm_idx.insert("nose_root", nose_root_i);

    let br_target_y = 0.5 * (nr_y + nt_y);
    let br_cands: Vec<usize> = mb
        .iter()
        .copied()
        .filter(|&i| qy[i] > nt_y && qy[i] < nr_y)
        .collect();
    let bc = if br_cands.is_empty() { mb } else { &br_cands };
    lm_idx.insert(
        "nose_bridge",
        argmin_by(bc, |i| (qy[i] - br_target_y).powi(2) + 4.0 * qx[i].powi(2)),
    );

    // 3. Nose wings (alare) & nostrils (subalare).
    let nose_side_keys = [("nose_wing_l", "nostril_l"), ("nose_wing_r", "nostril_r")];
    for (si, sgn) in [1.0_f64, -1.0_f64].into_iter().enumerate() {
        let in_x_cont = (eye_cen[si].x.abs() - rx).max(0.55 * half_ipd);
        let tx_w = sgn * 0.72 * in_x_cont;
        let ty_w = nt_y - 0.025 * fh;
        let wing_cands: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                sgn * qx[i] > 0.35 * in_x_cont
                    && sgn * qx[i] < 1.15 * in_x_cont
                    && qy[i] > nt_y - 0.07 * fh
                    && qy[i] < nt_y + 0.025 * fh
                    && qz[i] > nt_z - 0.14 * fh
                    && sgn * nx[i] > 0.25
            })
            .collect();
        let wc = if wing_cands.is_empty() { nose_pool } else { &wing_cands };
        let wing_i = argmin_by(wc, |i| {
            1.5 * (qx[i] - tx_w).powi(2) + 2.2 * (qy[i] - ty_w).powi(2)
                - 0.003 * (qz[i] + 0.4 * sgn * qx[i])
                + 0.004 * cf_at(i)
        });
        lm_idx.insert(nose_side_keys[si].0, wing_i);

        let wx = qx[wing_i].abs();
        let wy = qy[wing_i];
        let mut nost_cands: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                sgn * qx[i] > 0.25 * wx
                    && sgn * qx[i] < 0.90 * wx
                    && qy[i] > nt_y - 0.055 * fh
                    && qy[i] < nt_y - 0.005 * fh
                    && qz[i] > nt_z - 0.13 * fh
                    && ny[i] < -0.15
            })
            .collect();
        if nost_cands.is_empty() {
            nost_cands = head_pts
                .iter()
                .copied()
                .filter(|&i| {
                    sgn * qx[i] > 0.20 * wx
                        && sgn * qx[i] < 0.92 * wx
                        && qy[i] > nt_y - 0.075 * fh
                        && qy[i] < nt_y + 0.01 * fh
                        && qz[i] > nt_z - 0.14 * fh
                })
                .collect();
        }
        let tx_n = sgn * 0.55 * wx;
        let ty_n = wy - 0.014 * fh;
        let nost_i = if nost_cands.is_empty() {
            wing_i
        } else {
            argmin_by(&nost_cands, |i| {
                (qx[i] - tx_n).powi(2) + 2.5 * (qy[i] - ty_n).powi(2) - 0.00010 * (-ny[i])
            })
        };
        lm_idx.insert(nose_side_keys[si].1, nost_i);
    }

    // 4. Brow ridge (inner, middle, outer).
    let brow_keys = [
        ("brow_inner_l", "brow_mid_l", "brow_outer_l"),
        ("brow_inner_r", "brow_mid_r", "brow_outer_r"),
    ];
    for (si, sgn) in [1.0_f64, -1.0_f64].into_iter().enumerate() {
        let cen = eye_cen[si];
        let in_x = cen.x - sgn * rx;
        let out_x = cen.x + sgn * rx;
        let ul_y = (cen.y + 1.28 * ry).max(qy[lm_idx[eye_keys[si].2]]);
        let span_x = 2.0 * rx;
        let targets = [
            (brow_keys[si].0, in_x + 0.05 * sgn * span_x, ul_y + 0.085 * fh),
            (brow_keys[si].1, cen.x, ul_y + 0.115 * fh),
            (brow_keys[si].2, out_x + 0.10 * sgn * span_x, ul_y + 0.088 * fh),
        ];
        for (bkey, tx, ty) in targets {
            let bcands: Vec<usize> = head_pts
                .iter()
                .copied()
                .filter(|&i| {
                    nz[i] > 0.25
                        && (qx[i] - tx).abs() < 0.55 * span_x
                        && qy[i] > ul_y + 0.03 * fh
                        && qy[i] < ul_y + 0.22 * fh
                })
                .collect();
            let bpool = if bcands.is_empty() { &head_pts } else { &bcands };
            lm_idx.insert(
                bkey,
                argmin_by(bpool, |i| {
                    4.0 * (qx[i] - tx).powi(2) + 2.5 * (qy[i] - ty).powi(2) - 0.003 * qz[i]
                        + 0.006 * cm_at(i)
                }),
            );
        }
    }

    // 5. Forehead top (trichion).
    let brow_y = 0.5 * (qy[lm_idx["brow_mid_l"]] + qy[lm_idx["brow_mid_r"]]);
    let fh_target_y = brow_y + 0.52 * (crown_y - brow_y);
    let fh_cands: Vec<usize> = mb
        .iter()
        .copied()
        .filter(|&i| qy[i] > brow_y + 0.12 * fh && qy[i] < crown_y - 0.05 * fh)
        .collect();
    let fhc = if fh_cands.is_empty() { mb } else { &fh_cands };
    lm_idx.insert(
        "forehead_top",
        argmin_by(fhc, |i| {
            (qy[i] - fh_target_y).powi(2) + 4.0 * qx[i].powi(2) + 0.0008 * (ny[i] - 0.48).powi(2)
        }),
    );

    // 6. Lips (upper, lower) and mouth corners (cheilion).
    let m_ymin = mouth_pool.iter().map(|&i| qy[i]).fold(f64::INFINITY, f64::min);
    let m_ymax = mouth_pool.iter().map(|&i| qy[i]).fold(f64::NEG_INFINITY, f64::max);
    let mh = (m_ymax - m_ymin).max(0.012);
    let mut lip_mid: Vec<usize> = head_pts
        .iter()
        .copied()
        .filter(|&i| {
            qx[i].abs() < 0.018 * fh
                && qy[i] >= m_ymin - 0.20 * mh
                && qy[i] <= (m_ymax + 0.15 * mh).min(nt_y - 0.04 * fh)
                && qz[i] > mc_z - 0.15 * fh
                && sreg[i] != r_nose
        })
        .collect();
    if lip_mid.len() < 5 {
        lip_mid = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                qx[i].abs() < 0.04 * fh
                    && qy[i] >= m_ymin - 0.20 * mh
                    && qy[i] <= nt_y - 0.03 * fh
                    && qz[i] > mc_z - 0.15 * fh
            })
            .collect();
    }
    let lm_pool = if lip_mid.is_empty() { mouth_pool } else { &lip_mid };
    let part_cands: Vec<usize> = lm_pool
        .iter()
        .copied()
        .filter(|&i| qy[i] >= m_ymin + 0.20 * mh && qy[i] <= m_ymax - 0.20 * mh)
        .collect();
    let pc = if part_cands.is_empty() { lm_pool } else { &part_cands };
    let stomion_i = argmin_by(pc, |i| qz[i] + 0.5 * qx[i].abs() - 0.002 * ny[i].abs());
    let st_y = qy[stomion_i];

    let fh_scale = (fh / 0.22).clamp(0.55, 1.35);
    let nost_y = 0.5 * (qy[lm_idx["nostril_l"]] + qy[lm_idx["nostril_r"]]);
    let up_max_y = (st_y + 0.015 * fh_scale)
        .min(0.45 * nt_y + 0.55 * st_y)
        .min(nost_y - 0.006 * fh_scale);
    let mut up_cands: Vec<usize> = lm_pool
        .iter()
        .copied()
        .filter(|&i| qy[i] > st_y + 0.0015 * fh_scale && qy[i] <= up_max_y && nz[i] > 0.50)
        .collect();
    if up_cands.is_empty() {
        up_cands = lm_pool
            .iter()
            .copied()
            .filter(|&i| qy[i] > st_y && qy[i] <= up_max_y + 0.006 * fh_scale)
            .collect();
    }
    let up_p = if up_cands.is_empty() { lm_pool } else { &up_cands };
    let ty_ul = st_y + 0.0075 * fh_scale;
    lm_idx.insert(
        "lip_upper",
        argmax_by(up_p, |i| qz[i] - 2.5 * qx[i].abs() - 0.05 * (qy[i] - ty_ul).abs()),
    );

    let lo_min_y = st_y - 0.017 * fh_scale;
    let mut lo_cands: Vec<usize> = lm_pool
        .iter()
        .copied()
        .filter(|&i| qy[i] >= lo_min_y && qy[i] < st_y - 0.0015 * fh_scale && nz[i] > 0.50)
        .collect();
    if lo_cands.is_empty() {
        lo_cands = lm_pool
            .iter()
            .copied()
            .filter(|&i| qy[i] >= lo_min_y - 0.006 * fh_scale && qy[i] < st_y)
            .collect();
    }
    let lo_p = if lo_cands.is_empty() { lm_pool } else { &lo_cands };
    let ty_ll = st_y - 0.0085 * fh_scale;
    let lip_lower_i = argmax_by(lo_p, |i| qz[i] - 2.5 * qx[i].abs() - 0.05 * (qy[i] - ty_ll).abs());
    lm_idx.insert("lip_lower", lip_lower_i);

    let mouth_half_w = mouth_pool.iter().map(|&i| qx[i].abs()).fold(0.015_f64, f64::max);
    for (sgn, key) in [(1.0_f64, "mouth_corner_l"), (-1.0_f64, "mouth_corner_r")] {
        let slit_cands: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                sgn * qx[i] > 0.30 * mouth_half_w
                    && sgn * qx[i] < 0.85 * mouth_half_w
                    && (qy[i] - st_y).abs() < 0.35 * mh
                    && qz[i] > mc_z - 0.10 * fh
            })
            .collect();
        let sc = if slit_cands.is_empty() { mouth_pool } else { &slit_cands };
        let tx_mc = sgn * 0.68 * mouth_half_w;
        lm_idx.insert(
            key,
            argmin_by(sc, |i| {
                1.5 * (qx[i] - tx_mc).powi(2) + 2.5 * (qy[i] - st_y).powi(2) - 0.003 * cf_at(i).max(0.0)
            }),
        );
    }

    // 7. Chin (pogonion).
    let ll_y = qy[lip_lower_i];
    let mut chin_cands: Vec<usize> = head_pts
        .iter()
        .copied()
        .filter(|&i| {
            qx[i].abs() < 0.018 * fh
                && qy[i] > ll_y - 0.36 * fh
                && qy[i] < ll_y - 0.05 * fh
                && nz[i] > 0.35
                && qz[i] > mc_z - 0.22 * fh
        })
        .collect();
    if chin_cands.is_empty() {
        chin_cands = head_pts
            .iter()
            .copied()
            .filter(|&i| qx[i].abs() < 0.04 * fh && qy[i] > ll_y - 0.36 * fh && qy[i] < ll_y - 0.04 * fh && nz[i] > 0.25)
            .collect();
    }
    let ch_p = if chin_cands.is_empty() { &head_pts } else { &chin_cands };
    let ty_ch = ll_y - 0.14 * fh;
    let chin_i = argmax_by(ch_p, |i| {
        qz[i] + 0.008 * nz[i] - 2.0 * qx[i].abs() - 0.25 * (qy[i] - ty_ch).abs()
    });
    let chin_y = qy[chin_i];
    lm_idx.insert("chin", chin_i);

    // 8. Cheekbones (zygomatic / malar prominence high point, directly under-lateral to eye_outer).
    for (si, (sgn, key, llk, eok)) in [
        (1.0_f64, "cheekbone_l", "eye_lower_lid_l", "eye_outer_l"),
        (-1.0_f64, "cheekbone_r", "eye_lower_lid_r", "eye_outer_r"),
    ]
    .into_iter()
    .enumerate()
    {
        let cen = eye_cen[si];
        let ll_i = lm_idx[llk];
        let eo_i = lm_idx[eok];
        let out_x = (cen.x.abs() + rx).max(qx[eo_i].abs());
        let llid_y = (cen.y - 1.22 * ry).min(qy[ll_i]);
        let tx_cb = sgn * 1.03 * out_x;
        let ty_cb = 0.72 * llid_y + 0.28 * nt_y;
        let min_eye_d2 = (0.0115 * fh_scale).powi(2);
        let far_from_eye = |i: usize| -> bool {
            let d_ll = (qx[i] - qx[ll_i]).powi(2) + (qy[i] - qy[ll_i]).powi(2) + (qz[i] - qz[ll_i]).powi(2);
            let d_eo = (qx[i] - qx[eo_i]).powi(2) + (qy[i] - qy[eo_i]).powi(2) + (qz[i] - qz[eo_i]).powi(2);
            d_ll >= min_eye_d2 && d_eo >= min_eye_d2
        };
        let mut cb_cands: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                sgn * qx[i] > 0.80 * out_x
                    && sgn * qx[i] < 1.32 * out_x
                    && qy[i] > 0.35 * llid_y + 0.65 * nt_y
                    && qy[i] < llid_y - 0.006 * fh_scale
                    && nz[i] > 0.45
                    && sgn * nx[i] > 0.15
                    && ny[i] > 0.0
                    && far_from_eye(i)
            })
            .collect();
        if cb_cands.is_empty() {
            cb_cands = head_pts
                .iter()
                .copied()
                .filter(|&i| {
                    sgn * qx[i] > 0.78 * out_x
                        && sgn * qx[i] < 1.45 * out_x
                        && qy[i] > st_y + 0.08 * fh
                        && qy[i] < llid_y
                        && nz[i] > 0.25
                        && sgn * nx[i] > 0.10
                        && ny[i] > 0.0
                        && far_from_eye(i)
                })
                .collect();
        }
        if cb_cands.is_empty() {
            cb_cands = head_pts
                .iter()
                .copied()
                .filter(|&i| {
                    sgn * qx[i] > 0.78 * out_x
                        && sgn * qx[i] < 1.45 * out_x
                        && qy[i] > st_y + 0.08 * fh
                        && qy[i] < llid_y
                        && nz[i] > 0.25
                        && sgn * nx[i] > 0.10
                })
                .collect();
        }
        let cbp = if cb_cands.is_empty() { &head_pts } else { &cb_cands };
        lm_idx.insert(
            key,
            argmin_by(cbp, |i| {
                3.0 * (qx[i] - tx_cb).powi(2) + 3.0 * (qy[i] - ty_cb).powi(2)
                    - 0.003 * qz[i]
                    + 0.004 * cm_at(i)
            }),
        );
    }

    // 9. Ears (top, tip, lobe, root): on F1 free-standing ear inserts (`is_ear_interior`),
    //    isolate the protruding pinna directly from `FaceZone::Ear` (excluding sulcus floor)
    //    for 0.0 mm L/R symmetry and zero jaw/scalp contamination.
    let ear_specs = [
        (1.0_f64, r_ear_l, "ear_top_l", "ear_tip_l", "ear_lobe_l", "ear_root_l"),
        (-1.0_f64, r_ear_r, "ear_top_r", "ear_tip_r", "ear_lobe_r", "ear_root_r"),
    ];
    for (sgn, er_reg, k_top, k_tip, k_lobe, k_root) in ear_specs {
        let f1_ear: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| is_ear_interior[i] && sgn * qx[i] > 0.0)
            .collect();
        if f1_ear.len() >= 16 {
            let max_ax = f1_ear.iter().map(|&i| sgn * qx[i]).fold(f64::NEG_INFINITY, f64::max);
            let min_ax = f1_ear.iter().map(|&i| sgn * qx[i]).fold(f64::INFINITY, f64::min);
            let span_x = (max_ax - min_ax).max(0.004);
            // Outer protruding pinna (excludes the deep cranioauricular sulcus floor & deep concha).
            let mut pinna: Vec<usize> = f1_ear
                .iter()
                .copied()
                .filter(|&i| sgn * qx[i] >= min_ax + 0.35 * span_x)
                .collect();
            if pinna.len() < 8 {
                pinna = f1_ear.clone();
            }
            let p_ymin = pinna.iter().map(|&i| qy[i]).fold(f64::INFINITY, f64::min);
            let p_ymax = pinna.iter().map(|&i| qy[i]).fold(f64::NEG_INFINITY, f64::max);
            let p_zmin = pinna.iter().map(|&i| qz[i]).fold(f64::INFINITY, f64::min);
            let p_zmax = pinna.iter().map(|&i| qz[i]).fold(f64::NEG_INFINITY, f64::max);
            let p_h = (p_ymax - p_ymin).max(0.012);
            let p_ymid = 0.5 * (p_ymin + p_ymax);
            let p_zmid = 0.5 * (p_zmin + p_zmax);

            // `ear_top`: highest crown point on the upper helix rim.
            lm_idx.insert(
                k_top,
                argmax_by(&pinna, |i| qy[i] - 0.08 * (qz[i] - p_zmid).abs() + 0.12 * (sgn * qx[i])),
            );
            // `ear_tip`: posterosuperior peak on the outer helix rim.
            let tip_cands: Vec<usize> = pinna
                .iter()
                .copied()
                .filter(|&i| qy[i] >= p_ymid && qz[i] <= p_zmid + 0.15 * p_h)
                .collect();
            let tc = if tip_cands.is_empty() { &pinna } else { &tip_cands };
            lm_idx.insert(
                k_tip,
                argmax_by(tc, |i| 0.65 * qy[i] - 0.75 * qz[i] + 0.30 * (sgn * qx[i])),
            );
            // `ear_lobe`: lowest hanging point of the earlobe.
            let lobe_cands: Vec<usize> = pinna
                .iter()
                .copied()
                .filter(|&i| qy[i] <= p_ymid)
                .collect();
            let lc = if lobe_cands.is_empty() { &pinna } else { &lobe_cands };
            lm_idx.insert(
                k_lobe,
                argmin_by(lc, |i| {
                    qy[i] + 0.10 * (qz[i] - (p_zmid + 0.12 * p_h)).abs() - 0.12 * (sgn * qx[i])
                }),
            );
            // `ear_root`: anterior tragus/root attachment on the exact `sulcus` ring (`cage_ring == 1.0`),
            // staying fixed under `ears.size`/`ears.flare`/`ears.angle`.
            let sulcus_cands: Vec<usize> = f1_ear
                .iter()
                .copied()
                .filter(|&i| ear_ring_dist[i] == sulcus_ring_dist && (qy[i] - p_ymid).abs() < 0.45 * p_h)
                .collect();
            let root_cands: Vec<usize> = if !sulcus_cands.is_empty() {
                sulcus_cands
            } else {
                f1_ear
                    .iter()
                    .copied()
                    .filter(|&i| (qy[i] - p_ymid).abs() < 0.45 * p_h)
                    .collect()
            };
            let rc = if root_cands.is_empty() { &f1_ear } else { &root_cands };
            lm_idx.insert(
                k_root,
                argmax_by(rc, |i| {
                    qz[i] - 0.75 * (qy[i] - p_ymid).abs() - 0.30 * (sgn * qx[i])
                }),
            );
            continue;
        }
        let raw_ear: Vec<usize> = head_pts.iter().copied().filter(|&i| sreg[i] == er_reg).collect();
        let epool = if raw_ear.is_empty() { &head_pts } else { &raw_ear };
        let peak_ear = argmax_by(epool, |i| sgn * qx[i]);
        let max_ax = sgn * qx[peak_ear];
        let pe_y = qy[peak_ear];
        let pe_z = qz[peak_ear];
        let peak_conv = (-cf_at(peak_ear)).max(0.0012 * fh_scale);

        // Estimate local skull wall directly from concave ear-attachment sulcus vertices around the ear.
        let mut sulcus_xs: Vec<f64> = epool
            .iter()
            .copied()
            .filter(|&i| {
                cf_at(i) > 0.0002 * fh_scale
                    && sgn * qx[i] > max_ax - 0.030 * fh_scale
                    && (qy[i] - pe_y).abs() < 0.22 * fh
                    && (qz[i] - pe_z).abs() < 0.18 * fh
            })
            .map(|i| sgn * qx[i])
            .collect();
        let x_skull = if !sulcus_xs.is_empty() {
            sulcus_xs.sort_by(|a, b| a.total_cmp(b));
            sulcus_xs[sulcus_xs.len() / 2]
        } else {
            let fallback = head_pts
                .iter()
                .copied()
                .filter(|&i| {
                    sreg[i] == r_head
                        && sgn * qx[i] > 0.15 * fh
                        && (qz[i] - pe_z).abs() < 0.12 * fh
                        && qy[i] > pe_y + 0.18 * fh
                        && qy[i] < pe_y + 0.40 * fh
                })
                .map(|i| sgn * qx[i])
                .fold(f64::NEG_INFINITY, f64::max);
            if fallback.is_finite() { fallback } else { max_ax - 0.05 * fh }
        };
        let protrusion = (max_ax - x_skull).max(0.0);
        let x_cut = if protrusion > 0.008 * fh_scale {
            x_skull + 0.28 * protrusion
        } else if protrusion > 0.003 * fh_scale {
            x_skull + 0.18 * protrusion
        } else {
            max_ax - 0.022 * fh
        };
        let conv_cut = -0.14 * peak_conv;

        // Connected convex pinna component starting at `peak_ear`, blocked by the concave sulcus
        // and excluding flat lateral scalp vertices behind/above the helix.
        let pinna_cand: HashSet<usize> = epool
            .iter()
            .copied()
            .filter(|&i| {
                sgn * qx[i] >= x_cut
                    && cf_at(i) <= conv_cut
                    && (qy[i] - pe_y).abs() < 0.16 * fh
                    && qz[i] >= pe_z - 0.042 * fh
                    && qz[i] <= pe_z + 0.13 * fh
            })
            .collect();
        let mut pinna: Vec<usize> = Vec::new();
        if pinna_cand.contains(&peak_ear) {
            let mut comp_set = HashSet::new();
            let mut st = vec![peak_ear];
            comp_set.insert(peak_ear);
            while let Some(u) = st.pop() {
                for &v in &adj[u] {
                    if pinna_cand.contains(&v) && comp_set.insert(v) {
                        st.push(v);
                    }
                }
            }
            pinna = comp_set.into_iter().collect();
            pinna.sort_unstable();
        }
        // If `pinna` is very small (e.g., low-detail cage or flat ear), relax
        // convexity slightly while still refusing concave sulcus or scalp far from peak_ear.
        if pinna.len() < 6 {
            let relaxed_cand: HashSet<usize> = epool
                .iter()
                .copied()
                .filter(|&i| {
                    sgn * qx[i] >= x_skull + 0.12 * protrusion
                        && cf_at(i) < 0.0
                        && (qy[i] - pe_y).abs() < 0.15 * fh
                        && qz[i] >= pe_z - 0.042 * fh
                        && qz[i] <= pe_z + 0.12 * fh
                })
                .collect();
            if relaxed_cand.contains(&peak_ear) {
                let mut comp_set = HashSet::new();
                let mut st = vec![peak_ear];
                comp_set.insert(peak_ear);
                while let Some(u) = st.pop() {
                    for &v in &adj[u] {
                        if relaxed_cand.contains(&v) && comp_set.insert(v) {
                            st.push(v);
                        }
                    }
                }
                if comp_set.len() > pinna.len() {
                    pinna = comp_set.into_iter().collect();
                    pinna.sort_unstable();
                }
            }
        }
        if pinna.len() < 4 {
            let mut fallback: Vec<usize> = epool
                .iter()
                .copied()
                .filter(|&i| cf_at(i) <= 0.0002 * fh_scale)
                .collect();
            if fallback.len() < 4 {
                fallback = epool.to_vec();
            }
            let p_ref = sv[peak_ear];
            fallback.sort_by(|&a, &b| {
                sv[a].sub(p_ref).length_sq().total_cmp(&sv[b].sub(p_ref).length_sq())
            });
            fallback.truncate(14.min(fallback.len()));
            pinna = fallback;
        }

        let p_ymin = pinna.iter().map(|&i| qy[i]).fold(f64::INFINITY, f64::min);
        let p_ymax = pinna.iter().map(|&i| qy[i]).fold(f64::NEG_INFINITY, f64::max);
        let p_zmin = pinna.iter().map(|&i| qz[i]).fold(f64::INFINITY, f64::min);
        let p_zmax = pinna.iter().map(|&i| qz[i]).fold(f64::NEG_INFINITY, f64::max);
        let p_h = (p_ymax - p_ymin).max(0.012);
        let p_ymid = 0.5 * (p_ymin + p_ymax);
        let p_zmid = 0.5 * (p_zmin + p_zmax);

        // `ear_top`: highest point on the protruding ear pinna itself.
        lm_idx.insert(
            k_top,
            argmax_by(&pinna, |i| qy[i] - 0.08 * (qz[i] - p_zmid).abs() + 0.15 * (sgn * qx[i])),
        );

        // `ear_tip`: helix's highest, rearmost point on the outer protruding upper pinna rim itself.
        let x_outer_cut = x_skull + 0.50 * protrusion;
        let tip_cands: Vec<usize> = pinna
            .iter()
            .copied()
            .filter(|&i| {
                qy[i] >= p_ymid
                    && qz[i] <= p_zmid + 0.15 * p_h
                    && qz[i] >= pe_z - 0.030 * fh
                    && sgn * qx[i] >= x_outer_cut
            })
            .collect();
        let tip_cands = if tip_cands.is_empty() {
            pinna
                .iter()
                .copied()
                .filter(|&i| qy[i] >= p_ymid - 0.05 * p_h && qz[i] >= pe_z - 0.035 * fh)
                .collect()
        } else {
            tip_cands
        };
        let tc = if tip_cands.is_empty() { &pinna } else { &tip_cands };
        lm_idx.insert(
            k_tip,
            argmax_by(tc, |i| 0.70 * qy[i] - 0.70 * qz[i] + 0.35 * (sgn * qx[i])),
        );

        // `ear_lobe`: lowest convex point on the lower pinna (excluding concave under-ear sulcus).
        let mut lobe_pool: HashSet<usize> = pinna.iter().copied().collect();
        for _ in 0..2 {
            let frontier: Vec<usize> = lobe_pool.iter().copied().collect();
            for u in frontier {
                if qy[u] < p_ymid + 0.15 * p_h {
                    for &v in &adj[u] {
                        if head_set.contains(&v)
                            && sreg[v] == er_reg
                            && cf_at(v) < 0.00025 * fh_scale
                            && ny[v] < 0.25
                            && qz[v] >= p_zmin - 0.01 * fh_scale
                            && sgn * qx[v] > x_skull - 0.005 * fh_scale
                        {
                            lobe_pool.insert(v);
                        }
                    }
                }
            }
        }
        let mut lobe_cands: Vec<usize> = lobe_pool
            .into_iter()
            .filter(|&i| qy[i] < p_ymid && cf_at(i) < 0.00025 * fh_scale && ny[i] < 0.25 && qz[i] > p_zmid - 0.35 * p_h)
            .collect();
        lobe_cands.sort_unstable();
        let lc = if lobe_cands.is_empty() { &pinna } else { &lobe_cands };
        lm_idx.insert(
            k_lobe,
            argmin_by(lc, |i| {
                qy[i] + 0.15 * (qz[i] - (p_zmid + 0.15 * p_h)).abs() - 0.15 * (sgn * qx[i])
            }),
        );

        // `ear_root` (tragus): anterior-medial attachment of the pinna.
        let mut root_pool: HashSet<usize> = pinna.iter().copied().collect();
        for &u in &pinna {
            if qz[u] >= p_zmid {
                for &v in &adj[u] {
                    if head_set.contains(&v) && sreg[v] == er_reg && (qy[v] - p_ymid).abs() < 0.60 * p_h {
                        root_pool.insert(v);
                    }
                }
            }
        }
        let mut root_vec: Vec<usize> = root_pool.into_iter().collect();
        root_vec.sort_unstable();
        lm_idx.insert(
            k_root,
            argmax_by(&root_vec, |i| {
                qz[i] - 0.75 * (qy[i] - p_ymid).abs() - 0.35 * (sgn * qx[i])
            }),
        );
    }

    // 10. Jaw angle (gonion): search all outer head vertices below ear lobe (immune to mislabelled ear_r neck verts).
    for (sgn, k_lobe, k_root, k_jaw) in [
        (1.0_f64, "ear_lobe_l", "ear_root_l", "jaw_angle_l"),
        (-1.0_f64, "ear_lobe_r", "ear_root_r", "jaw_angle_r"),
    ] {
        let el_y = qy[lm_idx[k_lobe]];
        let er_z = qz[lm_idx[k_root]];
        let er_x = qx[lm_idx[k_root]].abs();
        let target_y = 0.45 * chin_y + 0.55 * el_y;
        let target_z = er_z + 0.03 * fh;
        let jaw_cands: Vec<usize> = head_pts
            .iter()
            .copied()
            .filter(|&i| {
                sgn * qx[i] > 0.45 * er_x
                    && qy[i] > chin_y - 0.03 * fh
                    && qy[i] < el_y - 0.01 * fh
                    && qz[i] > er_z - 0.14 * fh
                    && qz[i] < er_z + 0.22 * fh
                    && sgn * nx[i] > 0.20
                    && ny[i] < 0.10
            })
            .collect();
        let jc = if jaw_cands.is_empty() { &head_pts } else { &jaw_cands };
        lm_idx.insert(
            k_jaw,
            argmin_by(jc, |i| {
                2.2 * (qy[i] - target_y).powi(2) + 2.2 * (qz[i] - target_z).powi(2)
                    - 0.003 * (sgn * qx[i])
                    + 0.003 * cm_at(i)
            }),
        );
    }

    for &name in FACE_LANDMARK_NAMES {
        if let Some(&idx) = lm_idx.get(name) {
            out.insert(
                name.to_string(),
                FaceLandmark {
                    point: sv[idx],
                    body_point: body_point_ids[idx],
                },
            );
        }
    }
    out
}

// ===========================================================================
// Stage B: Fine face dials on the subdivided surface (`regions={...}`)
// ===========================================================================

/// True when any fine face sub-region or new face field (`angle`, `curve`, `square`, `fold`,
/// `point`, `flare`, `fullness`) is active in `regions`. Strictly false when only old cage
/// regions/fields (or defaults) are present, guaranteeing byte-for-byte parity.
pub fn has_face_surface_dials(regions: &BTreeMap<String, RegionDial>) -> bool {
    regions.iter().any(|(name, d)| {
        !d.is_identity()
            && (is_fine_face_region(name)
                || d.has_face_extra_fields()
                || (name == "jaw" && (d.width - 1.0).abs() > 1e-12)
                || (name == "nose"
                    && ((d.width - 1.0).abs() > 1e-12 || (d.length - 1.0).abs() > 1e-12))
                || (name == "mouth" && (d.width - 1.0).abs() > 1e-12))
    })
}

#[inline]
fn smoothstep01(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

/// C1 smoothstep with a flat plateau of `1.0` for `r <= flat` and smooth decay to `0.0` at `r = 1.0`.
#[inline]
fn plateau_smooth(r: f64, flat: f64) -> f64 {
    if r <= flat {
        1.0
    } else if r >= 1.0 {
        0.0
    } else {
        smoothstep01((1.0 - r) / (1.0 - flat).max(1e-6))
    }
}

/// Smooth radial exclusion: strictly 0.0 within `r_zero` of `p`, C1-ramping to 1.0 at `r_full`.
/// Guarantees 0.00 mm cross-talk on neighbouring landmarks without horizontal guillotine steps.
#[inline]
fn exclude_point(q: Vec3, p: Vec3, r_zero: f64, r_full: f64) -> f64 {
    let d = q.sub(p).length();
    if d <= r_zero {
        0.0
    } else if d >= r_full {
        1.0
    } else {
        smoothstep01((d - r_zero) / (r_full - r_zero).max(1e-6))
    }
}

/// Smoothly compress signed value `v` past `knee` via `tanh` so extreme `beyond_human` values
/// stay expressive without ever folding or exploding.
#[inline]
fn soft_signed(v: f64, knee: f64) -> f64 {
    let a = v.abs();
    if a <= knee {
        v
    } else {
        let cap = 0.55 * knee;
        v.signum() * (knee + cap * ((a - knee) / cap).tanh())
    }
}

/// Smoothly compress a positive scale factor `f` (1.0 = neutral) into `(min_f, max_f)` smoothly.
#[inline]
fn soft_factor(f: f64, min_f: f64, max_f: f64) -> f64 {
    if f >= 1.0 {
        let knee = 0.65 * (max_f - 1.0);
        let d = f - 1.0;
        if d <= knee {
            f
        } else {
            let cap = (max_f - 1.0) - knee;
            1.0 + knee + cap * ((d - knee) / cap.max(1e-6)).tanh()
        }
    } else {
        let knee = 0.65 * (1.0 - min_f);
        let d = 1.0 - f;
        if d <= knee {
            f
        } else {
            let cap = (1.0 - min_f) - knee;
            1.0 - (knee + cap * ((d - knee) / cap.max(1e-6)).tanh())
        }
    }
}

#[allow(dead_code)]
struct FaceCtx {
    origin: Vec3,
    ex: Vec3,
    ey: Vec3,
    ez: Vec3,
    fh: f64,
    hs: f64,
    levels: usize,
    neck_cut_y: f64,
    main_comp: Vec<bool>,
    sreg: Vec<u8>,
    r_ear_l: u8,
    r_ear_r: u8,
    lm_local: HashMap<String, Vec3>,
    lm_vert: HashMap<String, usize>,
    head_verts: Vec<usize>,
    head_faces: Vec<Vec<usize>>,
    base_face_norms: Vec<Vec3>,
    head_tris: Vec<[usize; 3]>,
    base_tri_norms: Vec<Vec3>,
    adj_head: Vec<Vec<usize>>,
    /// Subdivided vertices strictly inside an F1 eye socket (`mid`/`back` interior, NOT the outer lid rim).
    is_eye_socket_v: Vec<bool>,
    /// True when the mesh carries F1's free-standing ear insert (`FaceZone::Ear` faces present).
    has_f1_ear: bool,
    /// Smooth topological weight `0..1` on F1's free-standing ear pinna: strictly `0.0` on skull,
    /// `EAR_LOOP`, and `sulcus` (including `ear_root`), C1-feathered across `sulcus -> sulcus_out -> back`,
    /// and `1.0` across the entire protruding pinna (`back` through `concha_mid`).
    ear_pinna_w: Vec<f64>,
}

impl FaceCtx {
    #[inline]
    fn to_local(&self, p: Vec3) -> Vec3 {
        let d = p.sub(self.origin);
        Vec3::new(d.dot(self.ex), d.dot(self.ey), d.dot(self.ez))
    }

    #[inline]
    fn to_world(&self, q: Vec3) -> Vec3 {
        self.origin
            .add(self.ex.scale(q.x))
            .add(self.ey.scale(q.y))
            .add(self.ez.scale(q.z))
    }

    #[inline]
    fn lm(&self, name: &str) -> Vec3 {
        self.lm_local.get(name).copied().unwrap_or(Vec3::ZERO)
    }
}

fn build_face_ctx(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    sv: &[Vec3],
    sf: &[Vec<usize>],
    body_point_ids: &[u32],
    joints: &HashMap<String, Vec3>,
    levels: usize,
    data: &PersonBodyData,
) -> FaceCtx {
    let le = joints.get("l-eye").copied().unwrap_or(Vec3::new(0.03, 1.65, 0.08));
    let re = joints.get("r-eye").copied().unwrap_or(Vec3::new(-0.03, 1.65, 0.08));
    let neck_j = joints.get("neck").copied().unwrap_or(Vec3::new(0.0, 1.48, 0.0));
    let origin = le.add(re).scale(0.5);
    let ex = {
        let d = le.sub(re);
        let l = d.length();
        if l > 1e-9 { d.scale(1.0 / l) } else { Vec3::new(1.0, 0.0, 0.0) }
    };
    let ey = {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let u = up.sub(ex.scale(up.dot(ex)));
        let l = u.length();
        if l > 1e-9 { u.scale(1.0 / l) } else { up }
    };
    let ez = {
        let f = ex.cross(ey);
        let l = f.length();
        if l > 1e-9 { f.scale(1.0 / l) } else { Vec3::new(0.0, 0.0, 1.0) }
    };

    let base_lm = find_face_landmarks(
        cage_nv,
        cage_faces,
        sv,
        sf,
        body_point_ids,
        joints,
        levels,
        data,
    );
    let bp_to_idx: HashMap<u32, usize> = body_point_ids
        .iter()
        .enumerate()
        .map(|(i, &bp)| (bp, i))
        .collect();
    let mut lm_local = HashMap::with_capacity(base_lm.len());
    let mut lm_vert = HashMap::with_capacity(base_lm.len());
    for (k, v) in &base_lm {
        let d = v.point.sub(origin);
        lm_local.insert(k.clone(), Vec3::new(d.dot(ex), d.dot(ey), d.dot(ez)));
        if let Some(&vi) = bp_to_idx.get(&v.body_point) {
            lm_vert.insert(k.clone(), vi);
        }
    }

    let fh = {
        let mut y_max = f64::NEG_INFINITY;
        for p in sv {
            if p.y > y_max {
                y_max = p.y;
            }
        }
        let chin_y = base_lm.get("chin").map(|l| l.point.y).unwrap_or(neck_j.y + 0.04);
        (y_max - chin_y).max(0.11)
    };
    let hs = (fh / 0.225).clamp(0.55, 1.35);
    // Strict neck cutoff: never touch any vertex below the neck joint + small margin.
    let neck_cut_y = neck_j.y + 0.010 * hs;

    let sreg = propagate_surface_regions(cage_nv, cage_faces, sv.len(), levels, data);
    let (_, _, adj, main_comp) = mesh_geom(sv, sf);

    let head_verts: Vec<usize> = (0..sv.len())
        .filter(|&i| main_comp[i] && sv[i].y >= neck_cut_y)
        .collect();
    let in_head: Vec<bool> = (0..sv.len())
        .map(|i| main_comp[i] && sv[i].y >= neck_cut_y - 0.020 * hs)
        .collect();

    let mut head_faces = Vec::new();
    let mut base_face_norms = Vec::new();
    let mut head_tris = Vec::new();
    let mut base_tri_norms = Vec::new();
    for f in sf {
        if f.len() < 3 || !f.iter().any(|&vi| in_head[vi]) {
            continue;
        }
        let fn_v = poly_face_normal(sv, f);
        head_faces.push(f.clone());
        base_face_norms.push(fn_v);
        for k in 1..(f.len() - 1) {
            let a = f[0];
            let b = f[k];
            let c = f[k + 1];
            let n = sv[b].sub(sv[a]).cross(sv[c].sub(sv[a]));
            let l = n.length();
            if l > 1e-14 {
                head_tris.push([a, b, c]);
                base_tri_norms.push(n.scale(1.0 / l));
            }
        }
    }

    let find_reg = |name: &str| -> u8 {
        data.region_names
            .iter()
            .position(|r| r == name)
            .unwrap_or(0) as u8
    };
    let r_ear_l = find_reg("ear_l");
    let r_ear_r = find_reg("ear_r");

    let surf_zones = crate::person_head::classify_surface_face_zones(cage_nv, cage_faces, sf, levels);
    let mut is_outer_skin = vec![false; sv.len()];
    let mut touches_skin = vec![false; sv.len()];
    let mut touches_ear = vec![false; sv.len()];
    let mut touches_eye = vec![false; sv.len()];
    for (fi, f) in sf.iter().enumerate() {
        let z = surf_zones
            .get(fi)
            .copied()
            .unwrap_or(crate::person_head::FaceZone::Skin);
        match z {
            crate::person_head::FaceZone::Skin => {
                for &vi in f {
                    if vi < is_outer_skin.len() {
                        is_outer_skin[vi] = true;
                        touches_skin[vi] = true;
                    }
                }
            }
            crate::person_head::FaceZone::Ear => {
                for &vi in f {
                    if vi < is_outer_skin.len() {
                        is_outer_skin[vi] = true;
                        touches_ear[vi] = true;
                    }
                }
            }
            crate::person_head::FaceZone::EyeSocket => {
                for &vi in f {
                    if vi < touches_eye.len() {
                        touches_eye[vi] = true;
                    }
                }
            }
            crate::person_head::FaceZone::MouthCavity => {}
        }
    }
    let is_eye_socket_v: Vec<bool> = (0..sv.len())
        .map(|i| touches_eye[i] && !is_outer_skin[i])
        .collect();
    let has_f1_ear = touches_ear.iter().any(|&b| b);
    let mut ear_pinna_w = vec![0.0_f64; sv.len()];
    if has_f1_ear {
        let mut dist = vec![u32::MAX; sv.len()];
        let mut queue = std::collections::VecDeque::new();
        for i in 0..sv.len() {
            if touches_ear[i] && touches_skin[i] {
                dist[i] = 0;
                queue.push_back(i);
            }
        }
        while let Some(u) = queue.pop_front() {
            let nd = dist[u] + 1;
            for &nb in &adj[u] {
                if touches_ear[nb] && dist[nb] == u32::MAX {
                    dist[nb] = nd;
                    queue.push_back(nb);
                }
            }
        }
        let ring_step = (1usize << levels) as f64;
        for i in 0..sv.len() {
            if touches_ear[i] && dist[i] != u32::MAX {
                let cage_ring = (dist[i] as f64) / ring_step;
                // Ring 0 = `EAR_LOOP`, 0.5 = `ear_root`, 1.0 = `sulcus`, 2.0 = `sulcus_out`, 3.0 = `back`.
                // Keep skull + `ear_root` + `sulcus` strictly fixed (0.0), hinge smoothly across
                // `sulcus -> sulcus_out -> back` (1.0..2.75), and rotate the protruding pinna rigidly (1.0).
                ear_pinna_w[i] = smoothstep01((cage_ring - 1.0) / 1.75);
            }
        }
    }

    FaceCtx {
        origin,
        ex,
        ey,
        ez,
        fh,
        hs,
        levels,
        neck_cut_y,
        main_comp,
        sreg,
        r_ear_l,
        r_ear_r,
        lm_local,
        lm_vert,
        head_verts,
        head_faces,
        base_face_norms,
        head_tris,
        base_tri_norms,
        adj_head: adj,
        is_eye_socket_v,
        has_f1_ear,
        ear_pinna_w,
    }
}

#[inline]
fn poly_face_normal(verts: &[Vec3], f: &[usize]) -> Vec3 {
    let n = if f.len() == 4 {
        let p0 = verts[f[0]];
        let p1 = verts[f[1]];
        let p2 = verts[f[2]];
        let p3 = verts[f[3]];
        p1.sub(p0).cross(p2.sub(p0)).add(p3.sub(p2).cross(p0.sub(p2)))
    } else if f.len() >= 3 {
        let p0 = verts[f[0]];
        let mut acc = Vec3::ZERO;
        for k in 1..(f.len() - 1) {
            acc = acc.add(verts[f[k]].sub(p0).cross(verts[f[k + 1]].sub(p0)));
        }
        acc
    } else {
        Vec3::ZERO
    };
    let l = n.length();
    n.scale(1.0 / (l + 1e-15))
}

/// Group 1a: Eyes (`eye_l`, `eye_r` / group `eyes`: `size`, `width`, `length`, `move`, `angle`, `depth`, `fold`).
fn apply_eye_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    joints: &mut HashMap<String, Vec3>,
    regions: &BTreeMap<String, RegionDial>,
) {
    let hs = ctx.hs;
    let nr = ctx.lm("nose_root");
    let nb = ctx.lm("nose_bridge");
    let x_med_base = nr.x.abs().max(nb.x.abs());

    for (sgn, rname, ek_in, ek_out, ek_ul, ek_ll, bk_in, bk_mid, bk_out, ck, j_eye, j_ul, j_ll) in [
        (
            1.0_f64, "eye_l", "eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l",
            "brow_inner_l", "brow_mid_l", "brow_outer_l", "cheekbone_l",
            "l-eye", "l-upperlid", "l-lowerlid",
        ),
        (
            -1.0_f64, "eye_r", "eye_inner_r", "eye_outer_r", "eye_upper_lid_r", "eye_lower_lid_r",
            "brow_inner_r", "brow_mid_r", "brow_outer_r", "cheekbone_r",
            "r-eye", "r-upperlid", "r-lowerlid",
        ),
    ] {
        let Some(&dial) = regions.get(rname) else { continue; };
        if dial.is_identity() { continue; }

        let ein = ctx.lm(ek_in);
        let eout = ctx.lm(ek_out);
        let ul = ctx.lm(ek_ul);
        let ll = ctx.lm(ek_ll);
        let bin = ctx.lm(bk_in);
        let bmid = ctx.lm(bk_mid);
        let bout = ctx.lm(bk_out);
        let cb = ctx.lm(ck);

        // Piecewise-linear brow arch height `y_brow(x)` so the eye window follows the true brow
        // curve instead of chopping off `eye_outer` at `brow_inner.y`, while keeping all three
        // brow landmarks strictly at w = 0.
        let brow_arch_y = |x: f64| -> f64 {
            let ax = sgn * x;
            let x0 = sgn * bin.x;
            let x1 = sgn * bmid.x;
            let x2 = sgn * bout.x;
            if ax <= x0 {
                bin.y
            } else if ax <= x1 {
                let t = ((ax - x0) / (x1 - x0).max(1e-5)).clamp(0.0, 1.0);
                bin.y + t * (bmid.y - bin.y)
            } else if ax <= x2 {
                let t = ((ax - x1) / (x2 - x1).max(1e-5)).clamp(0.0, 1.0);
                bmid.y + t * (bout.y - bmid.y)
            } else {
                bout.y
            }
        };

        let cx = 0.5 * (ein.x + eout.x);
        let cy = 0.5 * (ul.y + ll.y);
        let cz = 0.5 * (ein.z + eout.z).max(ul.z.min(ll.z));
        let hw = (0.5 * (eout.x - ein.x).abs()).max(0.011 * hs);
        let hh = (0.5 * (ul.y - ll.y).abs()).max(0.004 * hs);

        // Strict boundaries so zero brow, cheekbone, or nose_root landmarks move.
        let x_med_cut = (x_med_base + 0.0040 * hs).max(0.0055 * hs);
        let rx = (hw * 2.15).max(hw + 0.028 * hs);
        let ry = ((bmid.y - cy).max(hh * 2.8)).clamp(0.018 * hs, 0.030 * hs);
        let rz = 0.048 * hs;

        let sx = soft_factor(dial.size * dial.width, 0.42, 1.85);
        let sy = soft_factor(dial.size * dial.length, 0.42, 1.85);
        let ang_rad = sgn * soft_signed(dial.angle, 32.0).to_radians();
        let depth_dz = -soft_signed(dial.depth - 1.0, 1.0) * 0.015 * hs;
        let mv = Vec3::new(
            soft_signed(dial.move_xyz.x, 0.0046) * hs,
            soft_signed(dial.move_xyz.y, 0.012) * hs,
            soft_signed(dial.move_xyz.z, 0.014) * hs,
        );
        let fold_v = soft_signed(dial.fold, 1.15);

        // Eyelid fold center (strictly on upper lid / supratarsal crease, zero at brow and lower lid)
        let fold_y = 0.85 * ul.y + 0.15 * bmid.y;
        let fold_z = ul.z;
        let fold_rx = (hw * 1.45).max(0.018 * hs);
        let fold_ry = ((bmid.y - fold_y).max(fold_y - ll.y)).max(0.009 * hs);

        let cur_ll_y = ll.y + mv.y - 1.05 * (sy - 1.0) * hh;
        let min_ul_y = cur_ll_y + 0.0015 * hs;

        for &i in &ctx.head_verts {
            let q = ctx.to_local(sv[i]);
            // Interior F1 eye-socket vertices (`mid`/`back`) on this eye's side follow the eye
            // dial at full weight `1.0` so the whole socket translates/scales/rotates/recesses
            // with zero shear against the lid rim!
            if ctx.is_eye_socket_v[i] {
                if sgn * q.x <= 0.0 {
                    continue;
                }
                let mut ldx = (q.x - cx) * (1.0 + 0.72 * (sx - 1.0));
                let mut ldy = (q.y - cy) * (1.0 + 1.15 * (sy - 1.0));
                if ang_rad.abs() > 1e-6 {
                    let (st, ct) = ang_rad.sin_cos();
                    let rdx = ct * ldx - st * ldy;
                    let rdy = st * ldx + ct * ldy;
                    ldx = rdx;
                    ldy = rdy;
                }
                let mut nq = Vec3::new(cx + ldx + mv.x, cy + ldy + mv.y, q.z + depth_dz + mv.z);
                if fold_v.abs() > 1e-6 && q.y > cy {
                    let wf = 0.65 * smoothstep01((q.y - cy) / (0.006 * hs));
                    if fold_v > 0.0 {
                        nq.y -= 0.0028 * fold_v * hs * wf;
                        nq.z += 0.0042 * fold_v * hs * wf;
                    } else {
                        let a = -fold_v;
                        nq.y += 0.0024 * a * hs * wf;
                        nq.z -= 0.0030 * a * hs * wf;
                    }
                    nq.y = nq.y.max(min_ul_y);
                }
                sv[i] = ctx.to_world(nq);
                continue;
            }
            let y_top_cut = brow_arch_y(q.x) - 0.0020 * hs;
            if sgn * q.x <= x_med_cut || q.y >= y_top_cut {
                continue;
            }
            let dx = q.x - cx;
            let dy = q.y - cy;
            let dz = q.z - cz;
            let r = ((dx / rx).powi(2) + (dy / ry).powi(2) + (dz / rz).powi(2)).sqrt();
            if r >= 1.0 {
                continue;
            }

            let ramp_top = smoothstep01((y_top_cut - q.y) / (0.0035 * hs));
            let excl_cb = exclude_point(q, cb, 0.0015 * hs, 0.0085 * hs);
            let ramp_med = smoothstep01((sgn * q.x - x_med_cut) / (0.0050 * hs));
            let w_main = plateau_smooth(r, 0.52) * ramp_top * excl_cb * ramp_med;

            let mut nq = q;
            if w_main > 1e-5 {
                // 1. Scale around eye center
                let mut ldx = dx * (1.0 + 0.72 * (sx - 1.0) * w_main);
                let mut ldy = dy * (1.0 + 1.15 * (sy - 1.0) * w_main);
                // 2. Canthal tilt rotation in XY
                if ang_rad.abs() > 1e-6 {
                    let th = ang_rad * w_main;
                    let (st, ct) = th.sin_cos();
                    let rdx = ct * ldx - st * ldy;
                    let rdy = st * ldx + ct * ldy;
                    ldx = rdx;
                    ldy = rdy;
                }
                nq.x = cx + ldx + mv.x * w_main;
                nq.y = cy + ldy + mv.y * w_main;
                nq.z = q.z + (depth_dz + mv.z) * w_main;
            }

            // 3. Upper eyelid fold (strictly above lower lid, strictly below brow)
            if fold_v.abs() > 1e-6 && q.y > ll.y + 0.0012 * hs && q.y < y_top_cut {
                let fdx = (q.x - cx) / fold_rx;
                let fdy = (q.y - fold_y) / fold_ry;
                let fdz = (q.z - fold_z) / (0.028 * hs);
                let fr = (fdx * fdx + fdy * fdy + fdz * fdz).sqrt();
                if fr < 1.0 {
                    let f_top = smoothstep01((y_top_cut - q.y) / (0.0045 * hs));
                    let f_bot = smoothstep01((q.y - (ll.y + 0.0012 * hs)) / (0.0040 * hs));
                    let wf = plateau_smooth(fr, 0.45) * f_top * f_bot * ramp_med;
                    if wf > 1e-5 {
                        if fold_v > 0.0 {
                            nq.y -= 0.0028 * fold_v * hs * wf;
                            nq.z += 0.0042 * fold_v * hs * wf;
                        } else {
                            let a = -fold_v;
                            nq.y += 0.0024 * a * hs * wf;
                            nq.z -= 0.0030 * a * hs * wf;
                        }
                        // Prevent upper lid from ever crossing below the lower lid.
                        if q.y >= cy {
                            nq.y = nq.y.max(min_ul_y);
                        }
                    }
                }
            }

            sv[i] = ctx.to_world(nq);
        }

        // Synchronize eye & eyelid joints with the shape.
        let eye_shift = ctx
            .ex
            .scale(mv.x)
            .add(ctx.ey.scale(mv.y))
            .add(ctx.ez.scale(mv.z + depth_dz));
        if let Some(j) = joints.get_mut(j_eye) {
            *j = j.add(eye_shift);
        }
        let ul_dy = 1.15 * (sy - 1.0) * hh + if fold_v > 0.0 { -0.0032 * fold_v * hs } else { 0.0026 * (-fold_v) * hs };
        let ul_dz = if fold_v > 0.0 { 0.0048 * fold_v * hs } else { -0.0030 * (-fold_v) * hs };
        if let Some(j) = joints.get_mut(j_ul) {
            *j = j.add(eye_shift).add(ctx.ey.scale(ul_dy)).add(ctx.ez.scale(ul_dz));
        }
        let ll_dy = -1.15 * (sy - 1.0) * hh;
        if let Some(j) = joints.get_mut(j_ll) {
            *j = j.add(eye_shift).add(ctx.ey.scale(ll_dy));
        }
    }
}

/// Group 1b: Brows (`brow_l`, `brow_r` / group `brows`: `move`, `depth`, `angle`, plus `size`/`width`/`length`).
fn apply_brow_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    regions: &BTreeMap<String, RegionDial>,
) {
    let hs = ctx.hs;
    let fh_top = ctx.lm("forehead_top");
    let nr = ctx.lm("nose_root");

    for (sgn, rname, bk_in, bk_mid, bk_out, ek_in, ek_out, ek_ul) in [
        (1.0_f64, "brow_l", "brow_inner_l", "brow_mid_l", "brow_outer_l", "eye_inner_l", "eye_outer_l", "eye_upper_lid_l"),
        (-1.0_f64, "brow_r", "brow_inner_r", "brow_mid_r", "brow_outer_r", "eye_inner_r", "eye_outer_r", "eye_upper_lid_r"),
    ] {
        let Some(&dial) = regions.get(rname) else { continue; };
        if dial.is_identity() { continue; }

        let bin = ctx.lm(bk_in);
        let bmid = ctx.lm(bk_mid);
        let bout = ctx.lm(bk_out);
        let ein = ctx.lm(ek_in);
        let eul = ctx.lm(ek_ul);
        let eout = ctx.lm(ek_out);

        // Piecewise-linear upper-eye arch `eye_arch_y(x)` so every eye landmark stays strictly
        // at w = 0 while `brow_outer` (lateral of `eye_outer`) keeps full downward travel.
        // Anchor the arch apex at least at the anatomical supraorbital crease height
        // (`~8.5 mm` scaled above the canthus line) so lowering the upper eyelid margin over
        // the iris never pulls `y_bot_cut` down into the recessed `EYE_LOOP` / `ORBIT_RING` fold.
        let eul_arch_y = eul.y.max(0.5 * (ein.y + eout.y) + 0.0085 * hs);
        let eye_arch_y = |x: f64| -> f64 {
            let ax = sgn * x;
            let x0 = sgn * ein.x;
            let x1 = sgn * eul.x;
            let x2 = sgn * eout.x;
            if ax <= x0 {
                ein.y
            } else if ax <= x1 {
                let t = ((ax - x0) / (x1 - x0).max(1e-5)).clamp(0.0, 1.0);
                ein.y + t * (eul_arch_y - ein.y)
            } else if ax <= x2 {
                let t = ((ax - x1) / (x2 - x1).max(1e-5)).clamp(0.0, 1.0);
                eul_arch_y + t * (eout.y - eul_arch_y)
            } else {
                let extra = ((ax - x2) / (0.015 * hs)).clamp(0.0, 1.0);
                eout.y - 0.006 * hs * extra
            }
        };

        // Strict borders so zero eye, nose_root, or forehead_top landmarks move.
        let y_top_cut = fh_top.y - 0.0080 * hs;
        let x_med_cut = (nr.x.abs() + 0.0040 * hs).max(0.0045 * hs);

        let cx = bmid.x;
        let cy = bmid.y;
        let cz = bmid.z;
        let bw = (0.5 * (bout.x - bin.x).abs()).max(0.018 * hs);
        let rx = bw * 1.45 + 0.020 * hs;
        let ry = ((y_top_cut - cy).min(0.026 * hs)).max((cy - eul_arch_y).max(0.014 * hs));
        let rz = 0.056 * hs;

        let sx = soft_factor(dial.size * dial.width, 0.45, 1.80);
        let sy = soft_factor(dial.size * dial.length, 0.45, 1.80);
        // Positive angle lifts outer brow and lowers inner brow (confirmed by reference).
        let ang_rad = sgn * soft_signed(dial.angle, 38.0).to_radians();
        let depth_dz = soft_signed(dial.depth - 1.0, 1.2) * 0.015 * hs;
        // Cap downward brow shift smoothly relative to the brow-to-upper-lid gap so pushing the
        // brow down on heavy brows never compresses into a crease above the upper eyelid.
        let gap_down = (bmid.y - eul_arch_y).max(0.010 * hs);
        let mv_y = if dial.move_xyz.y < 0.0 {
            soft_signed(dial.move_xyz.y * hs, (0.36 * gap_down).min(0.0052 * hs))
        } else {
            soft_signed(dial.move_xyz.y, 0.014) * hs
        };
        let mv = Vec3::new(
            soft_signed(dial.move_xyz.x, 0.012) * hs,
            mv_y,
            soft_signed(dial.move_xyz.z, 0.014) * hs,
        );

        for &i in &ctx.head_verts {
            if ctx.is_eye_socket_v[i] {
                continue;
            }
            let q = ctx.to_local(sv[i]);
            let y_bot_cut = eye_arch_y(q.x) + 0.0018 * hs;
            if sgn * q.x <= x_med_cut || q.y <= y_bot_cut || q.y >= y_top_cut {
                continue;
            }
            let dx = q.x - cx;
            let dy = q.y - cy;
            let dz = q.z - cz;
            let r = ((dx / rx).powi(2) + (dy / ry).powi(2) + (dz / rz).powi(2)).sqrt();
            if r >= 1.0 {
                continue;
            }
            let ramp_bot = smoothstep01((q.y - y_bot_cut) / (0.0040 * hs));
            let ramp_top = smoothstep01((y_top_cut - q.y) / (0.0085 * hs));
            let ramp_med = smoothstep01((sgn * q.x - x_med_cut) / (0.0050 * hs));
            let w = plateau_smooth(r, 0.55) * ramp_bot * ramp_top * ramp_med;
            if w <= 1e-5 {
                continue;
            }

            let mut ldx = dx * (1.0 + (sx - 1.0) * w);
            let mut ldy = dy * (1.0 + (sy - 1.0) * w);
            if ang_rad.abs() > 1e-6 {
                let th = ang_rad * w;
                let (st, ct) = th.sin_cos();
                let rdx = ct * ldx - st * ldy;
                let rdy = st * ldx + ct * ldy;
                ldx = rdx;
                ldy = rdy;
            }
            let mut nq = Vec3::new(
                cx + ldx + mv.x * w,
                cy + ldy + mv.y * w,
                q.z + (depth_dz + mv.z) * w,
            );
            // Keep brow strictly above the upper eye margin even at extreme negative moves/angles.
            let y_floor = eye_arch_y(nq.x) + 0.0018 * hs;
            nq.y = nq.y.max(y_floor);
            sv[i] = ctx.to_world(nq);
        }
    }
}

/// Fast local anti-fold polish: guarantees 0 turned triangles and 0 new `self_check` polygon folds
/// (`dot(n0, n1) < -0.20`) even at 2× ends or extreme `beyond_human` pulls.
fn polish_head_surface(ctx: &FaceCtx, sv_pre: &[Vec3], sv: &mut [Vec3], check_tris: bool, tri_dot_min: f64) {
    let n = sv.len();
    let mut moved = vec![false; n];
    let mut any = false;
    for &i in &ctx.head_verts {
        if sv[i].sub(sv_pre[i]).length_sq() > 1e-16 {
            moved[i] = true;
            any = true;
        }
    }
    if !any {
        return;
    }

    let active_tris: Vec<usize> = ctx
        .head_tris
        .iter()
        .enumerate()
        .filter(|(_, t)| moved[t[0]] || moved[t[1]] || moved[t[2]])
        .map(|(ti, _)| ti)
        .collect();
    let active_faces: Vec<usize> = ctx
        .head_faces
        .iter()
        .enumerate()
        .filter(|(_, f)| f.iter().any(|&v| moved[v]))
        .map(|(fi, _)| fi)
        .collect();
    if active_tris.is_empty() && active_faces.is_empty() {
        return;
    }

    // Collect all adjacent face pairs where at least one face touches a moved vertex.
    let mut face_edge_map: HashMap<(usize, usize), Vec<usize>> =
        HashMap::with_capacity(ctx.head_faces.len() * 2);
    for (fi, f) in ctx.head_faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            face_edge_map
                .entry(canon_edge(f[k], f[(k + 1) % m]))
                .or_default()
                .push(fi);
        }
    }
    let active_face_set: HashSet<usize> = active_faces.iter().copied().collect();
    let mut adj_pairs: Vec<(usize, usize)> = Vec::new();
    for fis in face_edge_map.values() {
        if fis.len() == 2 && (active_face_set.contains(&fis[0]) || active_face_set.contains(&fis[1])) {
            adj_pairs.push((fis[0], fis[1]));
        }
    }

    let mut cur_face_norms = ctx.base_face_norms.clone();
    for iter in 0..32 {
        let mut flipped_verts: HashSet<usize> = HashSet::new();
        let mut crease_verts: HashSet<usize> = HashSet::new();
        for &fi in &active_faces {
            let n_cur = poly_face_normal(sv, &ctx.head_faces[fi]);
            cur_face_norms[fi] = n_cur;
            if ctx.base_face_norms[fi].length_sq() > 0.5
                && n_cur.dot(ctx.base_face_norms[fi]) < 0.05
            {
                for &v in &ctx.head_faces[fi] {
                    flipped_verts.insert(v);
                }
            }
        }
        if check_tris {
            for &ti in &active_tris {
                if ctx.base_tri_norms[ti].length_sq() > 0.5 {
                    let [a, b, c] = ctx.head_tris[ti];
                    let cr = sv[b].sub(sv[a]).cross(sv[c].sub(sv[a]));
                    let l = cr.length();
                    if l <= 1e-18 || cr.scale(1.0 / l).dot(ctx.base_tri_norms[ti]) < tri_dot_min {
                        flipped_verts.insert(a);
                        flipped_verts.insert(b);
                        flipped_verts.insert(c);
                    }
                }
            }
        }
        for &(f0, f1) in &adj_pairs {
            if ctx.base_face_norms[f0].length_sq() <= 0.5
                || ctx.base_face_norms[f1].length_sq() <= 0.5
            {
                continue;
            }
            let d_base = ctx.base_face_norms[f0].dot(ctx.base_face_norms[f1]);
            if d_base >= -0.20 {
                let d_cur = cur_face_norms[f0].dot(cur_face_norms[f1]);
                if d_cur < -0.20 {
                    for &v in &ctx.head_faces[f0] {
                        crease_verts.insert(v);
                    }
                    for &v in &ctx.head_faces[f1] {
                        crease_verts.insert(v);
                    }
                }
            }
        }
        if flipped_verts.is_empty() && crease_verts.is_empty() {
            break;
        }
        let sv_snap = sv.to_vec();
        if !crease_verts.is_empty() {
            if iter < 8 {
                let mut smooth_set = crease_verts.clone();
                for &v in &crease_verts {
                    for &nb in &ctx.adj_head[v] {
                        if moved[nb] {
                            smooth_set.insert(nb);
                        }
                    }
                }
                for &v in &smooth_set {
                    if !moved[v] || flipped_verts.contains(&v) || ctx.adj_head[v].is_empty() {
                        continue;
                    }
                    let dv = sv_snap[v].sub(sv_pre[v]);
                    let mut avg = Vec3::ZERO;
                    for &nb in &ctx.adj_head[v] {
                        avg = avg.add(sv_snap[nb].sub(sv_pre[nb]));
                    }
                    avg = avg.scale(1.0 / (ctx.adj_head[v].len() as f64));
                    sv[v] = sv_pre[v].add(dv.scale(0.50).add(avg.scale(0.50)));
                }
            } else {
                // Only damp the actual creased vertices themselves, never clean neighbors.
                for &v in &crease_verts {
                    if !moved[v] || flipped_verts.contains(&v) {
                        continue;
                    }
                    let dv = sv_snap[v].sub(sv_pre[v]);
                    sv[v] = sv_pre[v].add(dv.scale(0.60));
                }
            }
        }
        for &v in &flipped_verts {
            if !moved[v] {
                continue;
            }
            let dv = sv_snap[v].sub(sv_pre[v]);
            if iter < 6 && !ctx.adj_head[v].is_empty() {
                let mut avg = Vec3::ZERO;
                for &nb in &ctx.adj_head[v] {
                    avg = avg.add(sv_snap[nb].sub(sv_pre[nb]));
                }
                avg = avg.scale(1.0 / (ctx.adj_head[v].len() as f64));
                sv[v] = sv_pre[v].add(dv.scale(0.45).add(avg.scale(0.55)));
            } else {
                sv[v] = sv_pre[v].add(dv.scale(0.55));
            }
        }
    }
}

/// Group 2: Nose (`nose_bridge`: `depth`, `curve`; `nose_tip`: `move`, `size`;
/// `nostril_l`/`nostril_r` / `nostrils`: `width`, `flare`).
fn apply_nose_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    regions: &BTreeMap<String, RegionDial>,
) {
    let hs = ctx.hs;
    let nr = ctx.lm("nose_root");
    let nb = ctx.lm("nose_bridge");
    let nt = ctx.lm("nose_tip");
    let nwl = ctx.lm("nose_wing_l");
    let nwr = ctx.lm("nose_wing_r");
    let nsl = ctx.lm("nostril_l");
    let nsr = ctx.lm("nostril_r");
    let ein_l = ctx.lm("eye_inner_l");
    let ein_r = ctx.lm("eye_inner_r");
    let bin_l = ctx.lm("brow_inner_l");
    let bin_r = ctx.lm("brow_inner_r");
    let lip_u = ctx.lm("lip_upper");

    // 2a. Nose bridge (`depth` = bridge height/projection, `curve` = snub to hooked).
    if let Some(&dial) = regions.get("nose_bridge") {
        if !dial.is_identity() {
            let y_top = (nr.y + 0.008 * hs).min(bin_l.y.min(bin_r.y) - 0.002 * hs);
            let y_bot = nt.y + 0.0025 * hs;
            let span_y = (y_top - y_bot).max(0.015 * hs);
            let max_x = ein_l.x.abs().min(ein_r.x.abs()) - 0.003 * hs;
            let rx = max_x.clamp(0.012 * hs, 0.022 * hs);
            let depth_dz = soft_signed(dial.depth - 1.0, 0.65) * 0.015 * hs;
            let curve_dz = soft_signed(dial.curve, 1.05) * 0.0075 * hs;
            let sx = soft_factor(dial.size * dial.width, 0.45, 1.80);
            let mv = Vec3::new(
                soft_signed(dial.move_xyz.x, 0.008) * hs,
                soft_signed(dial.move_xyz.y, 0.008) * hs,
                soft_signed(dial.move_xyz.z, 0.010) * hs,
            );
            let z_back = nr.z.min(nb.z) - 0.016 * hs;

            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                if q.y <= y_bot || q.y >= y_top || q.x.abs() >= rx || q.z <= z_back {
                    continue;
                }
                let wx = smoothstep01(1.0 - q.x.abs() / rx);
                let wz = smoothstep01((q.z - z_back) / (0.010 * hs));
                let t = ((q.y - y_bot) / span_y).clamp(0.0, 1.0);
                // Exclude eye_inner, brow_inner, nose_tip, and alar wings strictly.
                let excl = exclude_point(q, nt, 0.0025 * hs, 0.0095 * hs)
                    * exclude_point(q, nwl, 0.002 * hs, 0.009 * hs)
                    * exclude_point(q, nwr, 0.002 * hs, 0.009 * hs)
                    * exclude_point(q, ein_l, 0.002 * hs, 0.008 * hs)
                    * exclude_point(q, ein_r, 0.002 * hs, 0.008 * hs)
                    * exclude_point(q, bin_l, 0.002 * hs, 0.008 * hs)
                    * exclude_point(q, bin_r, 0.002 * hs, 0.008 * hs);
                if excl <= 1e-5 {
                    continue;
                }
                // `depth` acts broadly across the dorsum (smoothly fading at tip and brow)
                let w_depth = wx * wz * smoothstep01(t / 0.28) * smoothstep01((1.0 - t) / 0.22) * excl;
                // `curve` peaks sharply at the mid-bridge (0 at root and tip) for snub vs aquiline hump
                let bell = (std::f64::consts::PI * t).sin().max(0.0).powf(1.4);
                let w_curve = wx * wz * bell * excl;

                let mut nq = q;
                nq.x = q.x * (1.0 + (sx - 1.0) * w_depth) + mv.x * w_depth;
                nq.y += mv.y * w_depth;
                nq.z += depth_dz * w_depth + curve_dz * w_curve + mv.z * w_depth;
                sv[i] = ctx.to_world(nq);
            }
        }
    }

    // 2b. Nose tip (`move` = tip height Y, `size` = tip lobule size).
    if let Some(&dial) = regions.get("nose_tip") {
        if !dial.is_identity() {
            let wing_x = 0.5 * (nwl.x.abs() + nwr.x.abs());
            let rx = (0.85 * wing_x).clamp(0.012 * hs, 0.020 * hs);
            let ry = 0.018 * hs;
            let rz = 0.022 * hs;
            let tip_root = Vec3::new(nt.x, nt.y, nt.z - 0.014 * hs);
            let s_uni = soft_factor(dial.size, 0.42, 1.85);
            let sx = soft_factor(dial.size * dial.width, 0.42, 1.85);
            let sy = soft_factor(dial.size * dial.length, 0.42, 1.85);
            let sz = soft_factor(dial.size * dial.depth, 0.42, 1.85);
            let gap_dn = (nt.y - lip_u.y).max(0.008 * hs);
            let mv_y = if dial.move_xyz.y < 0.0 {
                soft_signed(dial.move_xyz.y * hs, (0.48 * gap_dn).min(0.0085 * hs))
            } else {
                soft_signed(dial.move_xyz.y, 0.012) * hs
            };
            let mv = Vec3::new(
                soft_signed(dial.move_xyz.x, 0.008) * hs,
                mv_y,
                soft_signed(dial.move_xyz.z, 0.010) * hs,
            );
            let _ = s_uni;

            let d_nt_lip = nt.sub(lip_u).length();
            let d_nt_nsl = nt.sub(nsl).length();
            let d_nt_nsr = nt.sub(nsr).length();
            let r_lip_out = (0.0072 * hs).min(0.88 * d_nt_lip).max(0.0015 * hs);
            let r_lip_in = (0.0018 * hs).min(0.35 * r_lip_out);
            let r_nsl_out = (0.0058 * hs).min(0.88 * d_nt_nsl).max(0.0012 * hs);
            let r_nsl_in = (0.0014 * hs).min(0.35 * r_nsl_out);
            let r_nsr_out = (0.0058 * hs).min(0.88 * d_nt_nsr).max(0.0012 * hs);
            let r_nsr_in = (0.0014 * hs).min(0.35 * r_nsr_out);
            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                let r = (((q.x - nt.x) / rx).powi(2)
                    + ((q.y - nt.y) / ry).powi(2)
                    + ((q.z - nt.z) / rz).powi(2))
                .sqrt();
                if r >= 1.0 {
                    continue;
                }
                let excl = exclude_point(q, lip_u, r_lip_in, r_lip_out)
                    * exclude_point(q, nb, 0.0025 * hs, 0.0100 * hs)
                    * exclude_point(q, nwl, 0.0016 * hs, 0.0072 * hs)
                    * exclude_point(q, nwr, 0.0016 * hs, 0.0072 * hs)
                    * exclude_point(q, nsl, r_nsl_in, r_nsl_out)
                    * exclude_point(q, nsr, r_nsr_in, r_nsr_out);
                let w = plateau_smooth(r, 0.45) * excl;
                if w <= 1e-5 {
                    continue;
                }
                let d = q.sub(tip_root);
                let nq = Vec3::new(
                    tip_root.x + d.x * (1.0 + 0.90 * (sx - 1.0) * w) + mv.x * w,
                    tip_root.y + d.y * (1.0 + 0.90 * (sy - 1.0) * w) + mv.y * w,
                    tip_root.z + d.z * (1.0 + 0.85 * (sz - 1.0) * w) + mv.z * w,
                );
                sv[i] = ctx.to_world(nq);
            }
        }
    }

    // 2c. Nostrils (`nostril_l`, `nostril_r` / group `nostrils`: `width`, `flare`).
    for (sgn, rname, wk, nk, mck, cbk) in [
        (1.0_f64, "nostril_l", "nose_wing_l", "nostril_l", "mouth_corner_l", "cheekbone_l"),
        (-1.0_f64, "nostril_r", "nose_wing_r", "nostril_r", "mouth_corner_r", "cheekbone_r"),
    ] {
        let Some(&dial) = regions.get(rname) else { continue; };
        if dial.is_identity() { continue; }

        let wpt = ctx.lm(wk);
        let npt = ctx.lm(nk);
        let mc = ctx.lm(mck);
        let cb = ctx.lm(cbk);
        let cen = Vec3::new(
            0.68 * wpt.x + 0.32 * npt.x,
            0.65 * wpt.y + 0.35 * npt.y,
            0.65 * wpt.z + 0.35 * npt.z,
        );
        let rx = 0.017 * hs;
        let ry = 0.014 * hs;
        let rz = 0.018 * hs;

        let sw = soft_factor(dial.size * dial.width, 0.42, 1.85);
        let sl = soft_factor(dial.size * dial.length, 0.45, 1.80);
        let sd = soft_factor(dial.size * dial.depth, 0.45, 1.80);
        let fl_raw = soft_signed(dial.flare, 2.2);
        // Beyond the normal [-1, +1] range on the inward side, soften smoothly so 2x extreme
        // `nostrils.flare = -2` never collapses the alar rim against the nasal septum.
        let fl = if fl_raw < -1.0 {
            -1.0 + 0.35 * (fl_raw + 1.0)
        } else {
            fl_raw
        };
        let mv = Vec3::new(
            soft_signed(dial.move_xyz.x, 0.008) * hs,
            soft_signed(dial.move_xyz.y, 0.008) * hs,
            soft_signed(dial.move_xyz.z, 0.008) * hs,
        );
        let width_dx = sgn * (sw - 1.0) * 0.014 * hs;

        for &i in &ctx.head_verts {
            let q = ctx.to_local(sv[i]);
            if sgn * q.x <= 0.0025 * hs {
                continue;
            }
            let r = (((q.x - cen.x) / rx).powi(2)
                + ((q.y - cen.y) / ry).powi(2)
                + ((q.z - cen.z) / rz).powi(2))
            .sqrt();
            if r >= 1.0 {
                continue;
            }
            let excl = exclude_point(q, nt, 0.0020 * hs, 0.0090 * hs)
                * exclude_point(q, nb, 0.0025 * hs, 0.0100 * hs)
                * exclude_point(q, lip_u, 0.0020 * hs, 0.0095 * hs)
                * exclude_point(q, mc, 0.0025 * hs, 0.0120 * hs)
                * exclude_point(q, cb, 0.0025 * hs, 0.0120 * hs);
            let ramp_med = smoothstep01((sgn * q.x - 0.0025 * hs) / (0.0040 * hs));
            let w = plateau_smooth(r, 0.40) * excl * ramp_med;
            if w <= 1e-5 {
                continue;
            }
            // Flare arches the outer alar rim outward, upward, and slightly forward.
            let flare_dx = sgn * 0.0058 * fl * hs;
            let flare_dy = 0.0028 * fl * hs;
            let flare_dz = 0.0020 * fl * hs;

            let mut nq = Vec3::new(
                q.x + (width_dx + flare_dx + mv.x) * w,
                q.y + ((sl - 1.0) * 0.008 * hs + flare_dy + mv.y) * w,
                q.z + ((sd - 1.0) * 0.008 * hs + flare_dz + mv.z) * w,
            );
            // Keep nostril opening clear of the midline septum (never closes shut at 2x low end).
            let min_ax = (0.35 * npt.x.abs()).max(0.0035 * hs);
            if sgn * nq.x < min_ax {
                nq.x = sgn * min_ax;
            }
            sv[i] = ctx.to_world(nq);
        }
    }

    // 2d. Coarse nose carrier on the subdivided surface (`nose.width`, `nose.length`):
    // Scales the whole nose cleanly (including alar wings & nostrils) with 0.00 mm bleed onto
    // forehead, brows, eyes, cheekbones, or lips.
    if let Some(&dial) = regions.get("nose") {
        let has_w = (dial.width - 1.0).abs() > 1e-6;
        let has_l = (dial.length - 1.0).abs() > 1e-6;
        if has_w || has_l {
            let sw = soft_factor(dial.width, 0.45, 1.75);
            let sl = soft_factor(dial.length, 0.45, 1.50);
            let cbl = ctx.lm("cheekbone_l");
            let cbr = ctx.lm("cheekbone_r");
            let mcl = ctx.lm("mouth_corner_l");
            let mcr = ctx.lm("mouth_corner_r");

            let wing_hw = (0.5 * (nwl.x.abs() + nwr.x.abs())).max(0.011 * hs);
            let eye_in_x = (0.5 * (ein_l.x.abs() + ein_r.x.abs())).max(wing_hw + 0.007 * hs);
            let rx = (wing_hw + 0.015 * hs).min(eye_in_x + 0.004 * hs);
            let flat_x = ((wing_hw + 0.0035 * hs) / rx).clamp(0.45, 0.80);

            let nose_bot_y = nwl.y.min(nwr.y).min(nsl.y).min(nsr.y).min(nt.y);
            let gap_nl = (nose_bot_y - lip_u.y).max(0.0010 * hs);
            let y_bot = (0.78 * lip_u.y + 0.22 * nose_bot_y)
                .min(nose_bot_y - 0.016 * hs)
                .max(lip_u.y + (0.0015 * hs).min(0.25 * gap_nl));
            let bot_fade = (0.85 * (nose_bot_y - y_bot)).clamp(0.0008 * hs, 0.008 * hs);
            let d_nose_lip = nsl
                .sub(lip_u)
                .length()
                .min(nsr.sub(lip_u).length())
                .min(nt.sub(lip_u).length())
                .min(nwl.sub(lip_u).length())
                .min(nwr.sub(lip_u).length());
            let lip_r_out = (0.0075 * hs).min(0.88 * d_nose_lip).max(0.0015 * hs);
            let lip_r_in = (0.0025 * hs).min(0.35 * lip_r_out);
            let y_top = (nr.y + 0.006 * hs).min(bin_l.y.min(bin_r.y) - 0.002 * hs);
            let z_back = (ein_l.z.min(ein_r.z) - 0.014 * hs).min(nwl.z.min(nwr.z) - 0.018 * hs);

            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                if q.x.abs() >= rx || q.y <= y_bot || q.y >= y_top || q.z <= z_back {
                    continue;
                }
                let wx = plateau_smooth(q.x.abs() / rx, flat_x);
                let wz = smoothstep01((q.z - z_back) / (0.012 * hs));
                let wt_bot = smoothstep01((q.y - y_bot) / bot_fade);
                let wt_top = smoothstep01((y_top - q.y) / (0.005 * hs));
                let excl = exclude_point(q, ein_l, 0.0030 * hs, 0.0120 * hs)
                    * exclude_point(q, ein_r, 0.0030 * hs, 0.0120 * hs)
                    * exclude_point(q, bin_l, 0.0035 * hs, 0.0140 * hs)
                    * exclude_point(q, bin_r, 0.0035 * hs, 0.0140 * hs)
                    * exclude_point(q, cbl, 0.0035 * hs, 0.0180 * hs)
                    * exclude_point(q, cbr, 0.0035 * hs, 0.0180 * hs)
                    * exclude_point(q, lip_u, lip_r_in, lip_r_out)
                    * exclude_point(q, mcl, 0.0030 * hs, 0.0120 * hs)
                    * exclude_point(q, mcr, 0.0030 * hs, 0.0120 * hs);
                let w = wx * wz * wt_bot * wt_top * excl;
                if w <= 1e-5 {
                    continue;
                }
                let mut piv_y = 0.45 * nr.y + 0.55 * nb.y;
                let y_floor = lip_u.y + (0.0022 * hs).min(0.45 * gap_nl);
                // When stretching downward (`sl > 1.0`) on a short philtrum,
                // lower the vertical pivot so the entire nose scales by exact `sl` (`0.00 mm`
                // internal nostril distortion) while `nose_bot_y` stays cleanly above `y_floor`.
                let sl_eff = sl;
                if sl_eff > 1.0 {
                    let avail_drop = (nose_bot_y - (y_floor + 0.0004 * hs)).max(0.0005 * hs);
                    let max_piv = nose_bot_y + avail_drop / (sl_eff - 1.0);
                    if piv_y > max_piv {
                        piv_y = max_piv.max(nose_bot_y);
                    }
                }
                let mut nq = q;
                if has_w {
                    nq.x = q.x * (1.0 + (sw - 1.0) * w);
                }
                if has_l {
                    // Pivot at mid-bridge and clamp Y to `[nose_bot_y, nr.y]` so the philtrum below
                    // the nose compresses gently over the full span to `lip_upper` without folding.
                    let y_clamped = q.y.clamp(nose_bot_y, nr.y);
                    nq.y = q.y + (y_clamped - piv_y) * (sl_eff - 1.0) * w;
                    if q.y > y_floor && nq.y < y_floor {
                        nq.y = y_floor;
                    }
                }
                sv[i] = ctx.to_world(nq);
            }
        }
    }
}

/// Group 3: Mouth & Lips (`lip_upper`, `lip_lower`, group `lips` with `fullness`/`size`;
/// `mouth_corner_l`/`mouth_corner_r` / `mouth_corners` with `move`).
fn apply_mouth_lip_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    joints: &mut HashMap<String, Vec3>,
    regions: &BTreeMap<String, RegionDial>,
) {
    let hs = ctx.hs;
    let lu = ctx.lm("lip_upper");
    let ll = ctx.lm("lip_lower");
    let mcl = ctx.lm("mouth_corner_l");
    let mcr = ctx.lm("mouth_corner_r");
    let nt = ctx.lm("nose_tip");
    let nsl = ctx.lm("nostril_l");
    let nsr = ctx.lm("nostril_r");
    let nwl = ctx.lm("nose_wing_l");
    let nwr = ctx.lm("nose_wing_r");
    let ch = ctx.lm("chin");

    // Horizontal parting plane between upper and lower vermilion lips: sit low enough below
    // `lip_upper` that the upper vermilion rim moves smoothly as one piece without folding.
    let lip_span = (lu.y - ll.y).max(0.004 * hs);
    let st_y = (0.5 * (mcl.y + mcr.y)).clamp(ll.y + 0.22 * lip_span, lu.y - 0.30 * lip_span);
    let mc_hw = (0.5 * (mcl.x.abs() + mcr.x.abs())).max(0.018 * hs);
    // Keep lip sculpting on the outer vermilion and off the deep interior closed mouth slit
    // so upper/lower lip thickness and mouth_corners never cross inside the mouth pocket.
    let mouth_z = (mcl.z.min(mcr.z) - 0.003 * hs).min(lu.z.min(ll.z) - 0.008 * hs);

    let mut mouth_j_dy = 0.0_f64;
    let mut mouth_j_dz = 0.0_f64;

    // 3a. Upper lip (`size`, `fullness`, plus `width`/`length`/`depth`/`move`), strictly above `st_y`.
    if let Some(&dial) = regions.get("lip_upper") {
        if !dial.is_identity() {
            let y_top = (lu.y + 0.011 * hs).min(0.45 * nt.y + 0.55 * lu.y);
            let y_top = y_top.max(lu.y + 0.006 * hs);
            let rx = (mc_hw * 0.96).max(0.016 * hs);
            let s_sz = soft_factor(dial.size * dial.length, 0.42, 1.85);
            let s_fl = soft_factor(dial.fullness * dial.depth, 0.50, 1.90);
            let s_w = soft_factor(dial.width, 0.50, 1.75);
            let mv = Vec3::new(
                soft_signed(dial.move_xyz.x, 0.008) * hs,
                soft_signed(dial.move_xyz.y, 0.008) * hs,
                soft_signed(dial.move_xyz.z, 0.008) * hs,
            );

            let dy_sz = (s_sz - 1.0) * 0.0085 * hs;
            let dz_sz = (s_sz - 1.0) * 0.0075 * hs;
            let dy_fl = (s_fl - 1.0) * 0.0038 * hs;
            let dz_fl = (s_fl - 1.0) * 0.0125 * hs;
            mouth_j_dy += 0.35 * (dy_sz + dy_fl + mv.y);
            mouth_j_dz += 0.45 * (dz_sz + dz_fl + mv.z);

            let mouth_z_u = if dz_sz + dz_fl + mv.z < 0.0 {
                mouth_z - 0.009 * hs
            } else {
                mouth_z
            };
            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                if q.y <= st_y || q.y >= y_top || q.x.abs() >= rx || q.z <= mouth_z_u {
                    continue;
                }
                let wx = plateau_smooth(q.x.abs() / rx, 0.35);
                let wz = smoothstep01((q.z - mouth_z_u) / (0.007 * hs));
                let up_fade = (0.75 * (lu.y - st_y)).clamp(0.0012 * hs, 0.0032 * hs);
                let t_bot = smoothstep01((q.y - st_y) / up_fade);
                let top_fade = (y_top - lu.y).clamp(0.0045 * hs, 0.0085 * hs);
                let t_top = smoothstep01((y_top - q.y) / top_fade);
                let excl = exclude_point(q, mcl, 0.0020 * hs, 0.0095 * hs)
                    * exclude_point(q, mcr, 0.0020 * hs, 0.0095 * hs)
                    * exclude_point(q, nt, 0.0020 * hs, 0.0085 * hs)
                    * exclude_point(q, nsl, 0.0020 * hs, 0.0085 * hs)
                    * exclude_point(q, nsr, 0.0020 * hs, 0.0085 * hs)
                    * exclude_point(q, nwl, 0.0020 * hs, 0.0090 * hs)
                    * exclude_point(q, nwr, 0.0020 * hs, 0.0090 * hs);
                let w = wx * wz * t_bot * t_top * excl;
                if w <= 1e-5 {
                    continue;
                }
                let mut nq = Vec3::new(
                    q.x * (1.0 + (s_w - 1.0) * w) + mv.x * w,
                    q.y + (dy_sz + dy_fl + mv.y) * w,
                    q.z + (dz_sz + dz_fl + mv.z) * w,
                );
                // Upper lip never crosses below the parting plane into lower lip.
                nq.y = nq.y.max(st_y + 0.0005 * hs);
                sv[i] = ctx.to_world(nq);
            }
        }
    }

    // 3b. Lower lip (`size`, `fullness`, plus `width`/`length`/`depth`/`move`), strictly below `st_y`.
    if let Some(&dial) = regions.get("lip_lower") {
        if !dial.is_identity() {
            let y_bot = (ll.y - 0.013 * hs).max(0.45 * ch.y + 0.55 * ll.y);
            let y_bot = y_bot.min(ll.y - 0.004 * hs);
            let rx = (mc_hw * 0.96).max(0.016 * hs);
            let s_sz = soft_factor(dial.size * dial.length, 0.42, 1.85);
            let s_fl = soft_factor(dial.fullness * dial.depth, 0.50, 1.90);
            let s_w = soft_factor(dial.width, 0.50, 1.75);
            let mv = Vec3::new(
                soft_signed(dial.move_xyz.x, 0.008) * hs,
                soft_signed(dial.move_xyz.y, 0.008) * hs,
                soft_signed(dial.move_xyz.z, 0.008) * hs,
            );

            let dy_sz = -(s_sz - 1.0) * 0.0085 * hs;
            let dz_sz = (s_sz - 1.0) * 0.0075 * hs;
            let dy_fl = -(s_fl - 1.0) * 0.0038 * hs;
            let dz_fl = (s_fl - 1.0) * 0.0125 * hs;
            mouth_j_dy += 0.35 * (dy_sz + dy_fl + mv.y);
            mouth_j_dz += 0.45 * (dz_sz + dz_fl + mv.z);

            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                if q.y >= st_y || q.y <= y_bot || q.x.abs() >= rx || q.z <= mouth_z {
                    continue;
                }
                let wx = plateau_smooth(q.x.abs() / rx, 0.35);
                let wz = smoothstep01((q.z - mouth_z) / (0.007 * hs));
                let lo_fade = (0.85 * (st_y - ll.y)).clamp(0.0012 * hs, 0.0030 * hs);
                let t_top = smoothstep01((st_y - q.y) / lo_fade);
                let t_bot = smoothstep01((q.y - y_bot) / (0.0050 * hs));
                let excl = exclude_point(q, mcl, 0.0020 * hs, 0.0095 * hs)
                    * exclude_point(q, mcr, 0.0020 * hs, 0.0095 * hs)
                    * exclude_point(q, ch, 0.0025 * hs, 0.0110 * hs);
                let w = wx * wz * t_top * t_bot * excl;
                if w <= 1e-5 {
                    continue;
                }
                let mut nq = Vec3::new(
                    q.x * (1.0 + (s_w - 1.0) * w) + mv.x * w,
                    q.y + (dy_sz + dy_fl + mv.y) * w,
                    q.z + (dz_sz + dz_fl + mv.z) * w,
                );
                // Lower lip never crosses above the parting plane into upper lip.
                nq.y = nq.y.min(st_y - 0.0005 * hs);
                sv[i] = ctx.to_world(nq);
            }
        }
    }

    // 3c. Mouth corners (`mouth_corner_l`, `mouth_corner_r` / group `mouth_corners`: `move`).
    let mut corner_mv_sum = Vec3::ZERO;
    let mut corner_mv_cnt = 0.0_f64;
    for (sgn, rname, mck, nwk, cbk, jak) in [
        (1.0_f64, "mouth_corner_l", "mouth_corner_l", "nose_wing_l", "cheekbone_l", "jaw_angle_l"),
        (-1.0_f64, "mouth_corner_r", "mouth_corner_r", "nose_wing_r", "cheekbone_r", "jaw_angle_r"),
    ] {
        let Some(&dial) = regions.get(rname) else { continue; };
        if dial.is_identity() { continue; }

        let mc = ctx.lm(mck);
        let nw = ctx.lm(nwk);
        let cb = ctx.lm(cbk);
        let ja = ctx.lm(jak);
        let rx = (mc.x.abs() * 1.25).max(0.036 * hs);
        let ry = 0.034 * hs;
        let rz = 0.038 * hs;
        let mv = Vec3::new(
            soft_signed(dial.move_xyz.x, 0.006) * hs,
            soft_signed(dial.move_xyz.y, 0.0046) * hs,
            soft_signed(dial.move_xyz.z, 0.006) * hs,
        );
        let sd = soft_factor(dial.size * dial.depth, 0.50, 1.75);
        let x_med = 0.0025 * hs;
        let x_ramp = (0.65 * mc.x.abs()).max(0.014 * hs);
        let z_inner_max = 0.5 * (lu.z + ll.z) - 0.004 * hs;
        mouth_j_dy += 0.20 * mv.y;
        corner_mv_sum = corner_mv_sum.add(mv);
        corner_mv_cnt += 1.0;

        for &i in &ctx.head_verts {
            if ctx.is_eye_socket_v[i] {
                continue;
            }
            let q = ctx.to_local(sv[i]);
            if sgn * q.x <= x_med {
                continue;
            }
            let r = (((q.x - mc.x) / rx).powi(2)
                + ((q.y - mc.y) / ry).powi(2)
                + ((q.z - mc.z) / rz).powi(2))
            .sqrt();
            if r >= 1.0 {
                continue;
            }
            let excl = exclude_point(q, lu, 0.0020 * hs, 0.0075 * hs)
                * exclude_point(q, ll, 0.0020 * hs, 0.0075 * hs)
                * exclude_point(q, ch, 0.0025 * hs, 0.0120 * hs)
                * exclude_point(q, nt, 0.0025 * hs, 0.0110 * hs)
                * exclude_point(q, nsl, 0.0025 * hs, 0.0110 * hs)
                * exclude_point(q, nsr, 0.0025 * hs, 0.0110 * hs)
                * exclude_point(q, nw, 0.0025 * hs, 0.0120 * hs)
                * exclude_point(q, cb, 0.0025 * hs, 0.0140 * hs)
                * exclude_point(q, ja, 0.0025 * hs, 0.0140 * hs);
            let ramp_med = smoothstep01((sgn * q.x - x_med) / x_ramp);
            // Deep inside the closed mouth slit (well behind outer vermilion), relax the medial
            // ramp so interior slit wedges move smoothly with the corner instead of kinking.
            let inner_t = smoothstep01((z_inner_max - q.z) / (0.004 * hs))
                * (1.0 - smoothstep01(((q.y - st_y).abs() - 0.005 * hs) / (0.005 * hs)));
            let ramp_eff = ramp_med.max(inner_t);
            let w = plateau_smooth(r, 0.55) * excl * ramp_eff;
            if w <= 1e-5 {
                continue;
            }
            let nq = Vec3::new(
                q.x + mv.x * w,
                q.y + mv.y * w,
                q.z + (mv.z + (sd - 1.0) * 0.008 * hs) * w,
            );
            sv[i] = ctx.to_world(nq);
        }
    }
    // Carry any midline deep interior mouth-slit hub vertices (well behind outer vermilion lips)
    // along with the average corner vertical shift so interior slit-cap wedges never invert.
    if corner_mv_cnt > 0.0 {
        let avg_mv = corner_mv_sum.scale(1.0 / corner_mv_cnt);
        let z_inner_max = lu.z.min(ll.z) - 0.008 * hs;
        let z_inner_min = mcl.z.min(mcr.z) - 0.022 * hs;
        for &i in &ctx.head_verts {
            let q = ctx.to_local(sv[i]);
            if q.x.abs() <= 0.0025 * hs
                && (q.y - st_y).abs() <= 0.010 * hs
                && q.z <= z_inner_max
                && q.z >= z_inner_min
            {
                let wz = smoothstep01((z_inner_max - q.z) / (0.004 * hs))
                    * (1.0 - smoothstep01(((q.y - st_y).abs() - 0.005 * hs) / (0.005 * hs)));
                let nq = Vec3::new(q.x, q.y + avg_mv.y * wz, q.z + avg_mv.z * wz);
                sv[i] = ctx.to_world(nq);
            }
        }
    }

    // 3d. Coarse mouth width carrier on the subdivided surface (`mouth.width`):
    // Uniformly scales mouth & lip width (plus detached inner mouth cavity) with 0.00 mm bleed
    // onto nostrils, nose wings, chin, or cheekbones.
    if let Some(&dial) = regions.get("mouth") {
        if (dial.width - 1.0).abs() > 1e-6 {
            let sw = soft_factor(dial.width, 0.45, 2.0);
            let cbl = ctx.lm("cheekbone_l");
            let cbr = ctx.lm("cheekbone_r");
            let jal = ctx.lm("jaw_angle_l");
            let jar = ctx.lm("jaw_angle_r");
            let rx = (mc_hw + 0.026 * hs).max(0.044 * hs);
            let flat_x = ((mc_hw + 0.004 * hs) / rx).clamp(0.45, 0.78);
            let y_top = (lu.y + 0.013 * hs).min(nsl.y.min(nsr.y).min(nt.y) - 0.003 * hs);
            let y_top = y_top.max(lu.y + 0.005 * hs);
            let y_bot = (ll.y - 0.014 * hs).max(ch.y + 0.004 * hs);
            let y_bot = y_bot.min(ll.y - 0.005 * hs);
            let z_back = (mcl.z.min(mcr.z) - 0.028 * hs).min(lu.z.min(ll.z) - 0.032 * hs);

            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                if q.x.abs() >= rx || q.y <= y_bot || q.y >= y_top || q.z <= z_back {
                    continue;
                }
                let wx = plateau_smooth(q.x.abs() / rx, flat_x);
                let wz = smoothstep01((q.z - z_back) / (0.018 * hs));
                let wt_bot = smoothstep01((q.y - y_bot) / (0.006 * hs).max(0.003 * hs));
                let wt_top = smoothstep01((y_top - q.y) / (0.006 * hs).max(0.003 * hs));
                let excl = exclude_point(q, nt, 0.0030 * hs, 0.0120 * hs)
                    * exclude_point(q, nsl, 0.0030 * hs, 0.0120 * hs)
                    * exclude_point(q, nsr, 0.0030 * hs, 0.0120 * hs)
                    * exclude_point(q, nwl, 0.0030 * hs, 0.0130 * hs)
                    * exclude_point(q, nwr, 0.0030 * hs, 0.0130 * hs)
                    * exclude_point(q, ch, 0.0030 * hs, 0.0130 * hs)
                    * exclude_point(q, cbl, 0.0035 * hs, 0.0180 * hs)
                    * exclude_point(q, cbr, 0.0035 * hs, 0.0180 * hs)
                    * exclude_point(q, jal, 0.0035 * hs, 0.0180 * hs)
                    * exclude_point(q, jar, 0.0035 * hs, 0.0180 * hs);
                let w = wx * wz * wt_bot * wt_top * excl;
                if w <= 1e-5 {
                    continue;
                }
                let nq = Vec3::new(q.x * (1.0 + (sw - 1.0) * w), q.y, q.z);
                sv[i] = ctx.to_world(nq);
            }
            // Scale detached inner-mouth cavity vertices coherently in X so teeth/cavity stay inside lips.
            for i in 0..sv.len() {
                if !ctx.main_comp[i] && sv[i].y >= ctx.neck_cut_y {
                    let q = ctx.to_local(sv[i]);
                    let nq = Vec3::new(q.x * sw, q.y, q.z);
                    sv[i] = ctx.to_world(nq);
                }
            }
        }
    }

    // Synchronize `mouth` joint with net lip/corner shift.
    if mouth_j_dy.abs() > 1e-6 || mouth_j_dz.abs() > 1e-6 {
        if let Some(j) = joints.get_mut("mouth") {
            *j = j.add(ctx.ey.scale(mouth_j_dy)).add(ctx.ez.scale(mouth_j_dz));
        }
    }
}

/// Group 4: Chin (`chin`: `length`, `depth`, `width`, `size`, `move`), Jaw angle
/// (`jaw.square` only — old jaw scale/move stay on the cage), and Cheekbones
/// (`cheekbone_l`/`cheekbone_r` / group `cheekbones`: `move`, `width`, `size`, `depth`).
fn apply_chin_jaw_cheekbone_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    joints: &mut HashMap<String, Vec3>,
    regions: &BTreeMap<String, RegionDial>,
) {
    let hs = ctx.hs;
    let ch = ctx.lm("chin");
    let ll = ctx.lm("lip_lower");
    let mcl = ctx.lm("mouth_corner_l");
    let mcr = ctx.lm("mouth_corner_r");
    let jal = ctx.lm("jaw_angle_l");
    let jar = ctx.lm("jaw_angle_r");
    let cbl = ctx.lm("cheekbone_l");
    let cbr = ctx.lm("cheekbone_r");

    let mut jaw_j_dy = 0.0_f64;
    let mut jaw_j_dz = 0.0_f64;

    // 4a. Chin (`length`: 0.70..1.40, `depth`: 0.65..1.45, plus `width`/`size`/`move`).
    if let Some(&dial) = regions.get("chin") {
        if !dial.is_identity() {
            let y_top = ll.y - 0.0025 * hs;
            let chin_h = (ll.y - ch.y).max(0.024 * hs);
            let rx = (0.56 * (jal.x.abs() + jar.x.abs())).clamp(0.040 * hs, 0.068 * hs);
            let ry = (chin_h * 1.18).max(0.036 * hs);
            let rz = 0.062 * hs;

            let s_len = soft_factor(dial.size * dial.length, 0.42, 1.85);
            let s_dep = soft_factor(dial.size * dial.depth, 0.38, 1.90);
            let s_w = soft_factor(dial.size * dial.width, 0.45, 1.85);
            let mv = Vec3::new(
                soft_signed(dial.move_xyz.x, 0.009) * hs,
                soft_signed(dial.move_xyz.y, 0.010) * hs,
                soft_signed(dial.move_xyz.z, 0.010) * hs,
            );
            // Length > 1 lengthens chin downward (-Y); depth > 1 projects chin forward (+Z).
            let dy_len = -(s_len - 1.0) * 0.022 * hs;
            let dz_dep = (s_dep - 1.0) * 0.024 * hs;
            jaw_j_dy += 0.28 * (dy_len + mv.y);
            jaw_j_dz += 0.35 * (dz_dep + mv.z);

            let max_chin_y = ll.y - 0.011 * hs;

            for &i in &ctx.head_verts {
                let wy = sv[i].y;
                if wy <= ctx.neck_cut_y {
                    continue;
                }
                let q = ctx.to_local(sv[i]);
                if q.y >= y_top {
                    continue;
                }
                let r = (((q.x - ch.x) / rx).powi(2)
                    + ((q.y - ch.y) / ry).powi(2)
                    + ((q.z - ch.z) / rz).powi(2))
                .sqrt();
                if r >= 1.0 {
                    continue;
                }
                let ramp_neck = smoothstep01((wy - ctx.neck_cut_y) / (0.016 * hs));
                let ramp_top = smoothstep01((y_top - q.y) / (0.008 * hs));
                let excl = exclude_point(q, ll, 0.0025 * hs, 0.0110 * hs)
                    * exclude_point(q, mcl, 0.0025 * hs, 0.0130 * hs)
                    * exclude_point(q, mcr, 0.0025 * hs, 0.0130 * hs)
                    * exclude_point(q, jal, 0.0030 * hs, 0.0160 * hs)
                    * exclude_point(q, jar, 0.0030 * hs, 0.0160 * hs);
                let w = plateau_smooth(r, 0.38) * ramp_neck * ramp_top * excl;
                if w <= 1e-5 {
                    continue;
                }
                let mut nq = Vec3::new(
                    q.x * (1.0 + 0.55 * (s_w - 1.0) * w) + mv.x * w,
                    q.y + (dy_len + mv.y) * w,
                    q.z + (dz_dep + mv.z) * w,
                );
                if q.y < max_chin_y {
                    nq.y = nq.y.min(max_chin_y);
                }
                let mut wp = ctx.to_world(nq);
                if wp.y < ctx.neck_cut_y + 0.001 * hs {
                    wp.y = ctx.neck_cut_y + 0.001 * hs;
                }
                sv[i] = wp;
            }
        }
    }

    // 4b. Jaw width (`jaw.width`) & Jaw angle (`jaw.square`: -1.0 soft/tapered .. +1.0 square/angular).
    if let Some(&dial) = regions.get("jaw") {
        if (dial.width - 1.0).abs() > 1e-6 {
            // Widen/narrow the entire lower mandibular arch (from chin sides through the lower
            // border of the mandible to both gonial angles), with zero reach into nose, mouth,
            // cheekbones, or upper ears (even where a gonial cage vertex had an `ear_*`
            // region label).
            let sw_jaw = soft_signed(dial.width - 1.0, 0.85);
            let nt = ctx.lm("nose_tip");
            for (sgn, r_ear_id, jak, mck, cbk, nwk, elk, erk, etk, etpk) in [
                (
                    1.0_f64, ctx.r_ear_l, "jaw_angle_l", "mouth_corner_l", "cheekbone_l",
                    "nose_wing_l", "ear_lobe_l", "ear_root_l", "ear_top_l", "ear_tip_l",
                ),
                (
                    -1.0_f64, ctx.r_ear_r, "jaw_angle_r", "mouth_corner_r", "cheekbone_r",
                    "nose_wing_r", "ear_lobe_r", "ear_root_r", "ear_top_r", "ear_tip_r",
                ),
            ] {
                let ja = ctx.lm(jak);
                let mc = ctx.lm(mck);
                let cb = ctx.lm(cbk);
                let nw = ctx.lm(nwk);
                let el = ctx.lm(elk);
                let er = ctx.lm(erk);
                let et = ctx.lm(etk);
                let etp = ctx.lm(etpk);

                let z_span = (ch.z - ja.z).max(0.04 * hs);
                let y_front = ch.y + 0.28 * (ll.y - ch.y).max(0.010 * hs);
                let y_back = ja.y + 0.35 * (el.y - ja.y).max(0.015 * hs);
                let ear_pinna_y = ja.y + 0.45 * (el.y - ja.y).max(0.015 * hs);

                for &i in &ctx.head_verts {
                    let wy = sv[i].y;
                    if wy <= ctx.neck_cut_y {
                        continue;
                    }
                    let q = ctx.to_local(sv[i]);
                    if sgn * q.x <= 0.004 * hs {
                        continue;
                    }
                    // Exclude upper ear pinna explicitly while keeping lower gonial vertices.
                    if ctx.sreg[i] == r_ear_id && q.y > ear_pinna_y {
                        continue;
                    }
                    let u = ((ch.z - q.z) / z_span).clamp(0.0, 1.4);
                    let y_top = y_front + smoothstep01(u.clamp(0.0, 1.0)) * (y_back - y_front);
                    let ramp_top = 1.0 - smoothstep01((q.y - y_top) / (0.022 * hs));
                    if ramp_top <= 1e-5 {
                        continue;
                    }
                    let ramp_back = smoothstep01((q.z - (ja.z - 0.042 * hs)) / (0.032 * hs));
                    if ramp_back <= 1e-5 {
                        continue;
                    }
                    let ramp_neck = smoothstep01((wy - ctx.neck_cut_y) / (0.018 * hs));
                    let ramp_med = smoothstep01((sgn * q.x - 0.005 * hs) / (0.022 * hs));
                    let excl = exclude_point(q, nt, 0.004 * hs, 0.020 * hs)
                        * exclude_point(q, nw, 0.004 * hs, 0.020 * hs)
                        * exclude_point(q, ll, 0.004 * hs, 0.016 * hs)
                        * exclude_point(q, mc, 0.004 * hs, 0.018 * hs)
                        * exclude_point(q, cb, 0.004 * hs, 0.022 * hs)
                        * exclude_point(q, el, 0.004 * hs, 0.018 * hs)
                        * exclude_point(q, er, 0.004 * hs, 0.018 * hs)
                        * exclude_point(q, et, 0.004 * hs, 0.018 * hs)
                        * exclude_point(q, etp, 0.004 * hs, 0.018 * hs);
                    let w = ramp_top * ramp_back * ramp_neck * ramp_med * excl;
                    if w <= 1e-5 {
                        continue;
                    }
                    let nq = Vec3::new(q.x + 0.36 * sw_jaw * q.x * w, q.y, q.z);
                    let mut wp = ctx.to_world(nq);
                    if wp.y < ctx.neck_cut_y + 0.001 * hs {
                        wp.y = ctx.neck_cut_y + 0.001 * hs;
                    }
                    sv[i] = wp;
                }
            }
        }
        if dial.square.abs() > 1e-6 {
            let sq = soft_signed(dial.square, 1.35);
            jaw_j_dy -= 0.15 * sq * 0.0045 * hs;

            for (sgn, jak, mck, cbk, elk, erk, etk, etpk) in [
                (
                    1.0_f64, "jaw_angle_l", "mouth_corner_l", "cheekbone_l",
                    "ear_lobe_l", "ear_root_l", "ear_top_l", "ear_tip_l",
                ),
                (
                    -1.0_f64, "jaw_angle_r", "mouth_corner_r", "cheekbone_r",
                    "ear_lobe_r", "ear_root_r", "ear_top_r", "ear_tip_r",
                ),
            ] {
                let ja = ctx.lm(jak);
                let mc = ctx.lm(mck);
                let cb = ctx.lm(cbk);
                let el = ctx.lm(elk);
                let er = ctx.lm(erk);
                let et = ctx.lm(etk);
                let etp = ctx.lm(etpk);

                let rx = 0.044 * hs;
                let ry = 0.044 * hs;
                let rz = 0.048 * hs;
                let x_med = 0.012 * hs;

                for &i in &ctx.head_verts {
                    let wy = sv[i].y;
                    if wy <= ctx.neck_cut_y {
                        continue;
                    }
                    let q = ctx.to_local(sv[i]);
                    if sgn * q.x <= x_med {
                        continue;
                    }
                    let r = (((q.x - ja.x) / rx).powi(2)
                        + ((q.y - ja.y) / ry).powi(2)
                        + ((q.z - ja.z) / rz).powi(2))
                    .sqrt();
                    if r >= 1.0 {
                        continue;
                    }
                    let ramp_neck = smoothstep01((wy - ctx.neck_cut_y) / (0.016 * hs));
                    let ramp_med = smoothstep01((sgn * q.x - x_med) / (0.016 * hs));
                    let excl = exclude_point(q, ch, 0.0030 * hs, 0.0180 * hs)
                        * exclude_point(q, ll, 0.0025 * hs, 0.0150 * hs)
                        * exclude_point(q, mc, 0.0025 * hs, 0.0160 * hs)
                        * exclude_point(q, cb, 0.0030 * hs, 0.0180 * hs)
                        * exclude_point(q, el, 0.0030 * hs, 0.0160 * hs)
                        * exclude_point(q, er, 0.0030 * hs, 0.0160 * hs)
                        * exclude_point(q, et, 0.0030 * hs, 0.0160 * hs)
                        * exclude_point(q, etp, 0.0030 * hs, 0.0160 * hs);
                    let w = plateau_smooth(r, 0.40) * ramp_neck * ramp_med * excl;
                    if w <= 1e-5 {
                        continue;
                    }
                    // +square broadens gonial corner outward (+sgn*X), drops it slightly (-Y),
                    // and squares the posterior corner (-Z); -square tapers inward & upward.
                    let nq = Vec3::new(
                        q.x + sgn * 0.0090 * sq * hs * w,
                        q.y - 0.0065 * sq * hs * w,
                        q.z - 0.0040 * sq * hs * w,
                    );
                    let mut wp = ctx.to_world(nq);
                    if wp.y < ctx.neck_cut_y + 0.001 * hs {
                        wp.y = ctx.neck_cut_y + 0.001 * hs;
                    }
                    sv[i] = wp;
                }
            }
        }
    }

    // 4c. Cheekbones (`cheekbone_l`, `cheekbone_r` / group `cheekbones`: `move`, `width`, `size`, `depth`).
    for (sgn, rname, cbk, llk, eoutk, eink, ulk, bok, nwk, nsk, mck, jak, erk, elk) in [
        (
            1.0_f64, "cheekbone_l", "cheekbone_l",
            "eye_lower_lid_l", "eye_outer_l", "eye_inner_l", "eye_upper_lid_l", "brow_outer_l",
            "nose_wing_l", "nostril_l", "mouth_corner_l", "jaw_angle_l", "ear_root_l", "ear_lobe_l",
        ),
        (
            -1.0_f64, "cheekbone_r", "cheekbone_r",
            "eye_lower_lid_r", "eye_outer_r", "eye_inner_r", "eye_upper_lid_r", "brow_outer_r",
            "nose_wing_r", "nostril_r", "mouth_corner_r", "jaw_angle_r", "ear_root_r", "ear_lobe_r",
        ),
    ] {
        let Some(&dial) = regions.get(rname) else { continue; };
        if dial.is_identity() { continue; }

        let cb = ctx.lm(cbk);
        let llid = ctx.lm(llk);
        let eout = ctx.lm(eoutk);
        let ein = ctx.lm(eink);
        let ulid = ctx.lm(ulk);
        let bout = ctx.lm(bok);
        let nw = ctx.lm(nwk);
        let ns = ctx.lm(nsk);
        let mc = ctx.lm(mck);
        let ja = ctx.lm(jak);
        let er = ctx.lm(erk);
        let el = ctx.lm(elk);

        let rx = 0.038 * hs;
        let ry = 0.040 * hs;
        let rz = 0.042 * hs;
        let sw = soft_factor(dial.size * dial.width, 0.42, 1.85);
        let sd = soft_factor(dial.size * dial.depth, 0.42, 1.85);
        let sl = soft_factor(dial.length, 0.45, 1.80);
        // Cap upward cheekbone shift smoothly relative to the under-eye gap so the lower lid
        // never compresses into a crease on smaller heads, without using a hard guillotine clamp.
        let gap_up = (llid.y.min(eout.y) - cb.y).max(0.012 * hs);
        let mv_y = if dial.move_xyz.y >= 0.0 {
            soft_signed(dial.move_xyz.y * hs, (0.85 * gap_up).min(0.0160 * hs))
        } else {
            soft_signed(dial.move_xyz.y * hs, 0.0075 * hs)
        };
        let mv = Vec3::new(
            soft_signed(dial.move_xyz.x, 0.009) * hs,
            mv_y,
            soft_signed(dial.move_xyz.z, 0.009) * hs,
        );
        let x_med = (nw.x.abs() + 0.003 * hs).max(0.012 * hs);

        for &i in &ctx.head_verts {
            if ctx.is_eye_socket_v[i] {
                continue;
            }
            let q = ctx.to_local(sv[i]);
            if sgn * q.x <= x_med {
                continue;
            }
            let r = (((q.x - cb.x) / rx).powi(2)
                + ((q.y - cb.y) / ry).powi(2)
                + ((q.z - cb.z) / rz).powi(2))
            .sqrt();
            if r >= 1.0 {
                continue;
            }
            let ramp_med = smoothstep01((sgn * q.x - x_med) / (0.012 * hs));
            let excl = exclude_point(q, llid, 0.0020 * hs, 0.0110 * hs)
                * exclude_point(q, eout, 0.0020 * hs, 0.0110 * hs)
                * exclude_point(q, ein, 0.0020 * hs, 0.0110 * hs)
                * exclude_point(q, ulid, 0.0020 * hs, 0.0110 * hs)
                * exclude_point(q, bout, 0.0025 * hs, 0.0130 * hs)
                * exclude_point(q, nw, 0.0020 * hs, 0.0110 * hs)
                * exclude_point(q, ns, 0.0020 * hs, 0.0110 * hs)
                * exclude_point(q, mc, 0.0025 * hs, 0.0140 * hs)
                * exclude_point(q, ja, 0.0030 * hs, 0.0160 * hs)
                * exclude_point(q, er, 0.0030 * hs, 0.0160 * hs)
                * exclude_point(q, el, 0.0030 * hs, 0.0160 * hs);
            let w = plateau_smooth(r, 0.30) * ramp_med * excl;
            if w <= 1e-5 {
                continue;
            }
            // Width pushes malar arch outward (+sgn*X) and forward (+Z) for sculpted 3D cheekbones.
            let dx_w = sgn * (sw - 1.0) * 0.022 * hs;
            let dz_w = (sw - 1.0) * 0.010 * hs + (sd - 1.0) * 0.014 * hs;
            let dy_l = (sl - 1.0) * 0.010 * hs;
            let nq = Vec3::new(
                q.x + (dx_w + mv.x) * w,
                q.y + (dy_l + mv.y) * w,
                q.z + (dz_w + mv.z) * w,
            );
            sv[i] = ctx.to_world(nq);
        }
    }
    let _ = (cbl, cbr);

    // Synchronize `jaw` joint with chin/jaw shift.
    if jaw_j_dy.abs() > 1e-6 || jaw_j_dz.abs() > 1e-6 {
        if let Some(j) = joints.get_mut("jaw") {
            *j = j.add(ctx.ey.scale(jaw_j_dy)).add(ctx.ez.scale(jaw_j_dz));
        }
    }
}

/// Group 5: Ears (`ear_l`/`ear_r` / `ears`: `flare`, `angle` only — old scale/move stay on cage;
/// `ear_lobe_l`/`ear_lobe_r` / `ear_lobes`: `size`; `ear_tip_l`/`ear_tip_r` / `ear_tips`: `point`,
/// built from the helix rim of the upper third of the pinna with fixed point layout).
fn apply_ear_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    regions: &BTreeMap<String, RegionDial>,
) {
    let hs = ctx.hs;

    for (sgn, r_ear_id, r_ear, r_lobe, r_tip, erk, etk, etpk, elk, jak, cbk, bok, eok) in [
        (
            1.0_f64, ctx.r_ear_l, "ear_l", "ear_lobe_l", "ear_tip_l",
            "ear_root_l", "ear_top_l", "ear_tip_l", "ear_lobe_l",
            "jaw_angle_l", "cheekbone_l", "brow_outer_l", "eye_outer_l",
        ),
        (
            -1.0_f64, ctx.r_ear_r, "ear_r", "ear_lobe_r", "ear_tip_r",
            "ear_root_r", "ear_top_r", "ear_tip_r", "ear_lobe_r",
            "jaw_angle_r", "cheekbone_r", "brow_outer_r", "eye_outer_r",
        ),
    ] {
        let er = ctx.lm(erk);
        let et = ctx.lm(etk);
        let etp = ctx.lm(etpk);
        let el = ctx.lm(elk);
        let ja = ctx.lm(jak);
        let cb = ctx.lm(cbk);
        let bout = ctx.lm(bok);
        let eout = ctx.lm(eok);

        let ear_h = (et.y - el.y).max(0.030 * hs);
        let ear_z_min = etp.z.min(et.z).min(el.z);
        let ear_z_max = er.z.max(et.z).max(el.z);
        let ear_d = (ear_z_max - ear_z_min).max(0.018 * hs);
        let x_root = sgn * er.x;
        let x_outer = (sgn * etp.x).max(sgn * et.x).max(sgn * el.x);
        let x_min_lm = x_root.min(sgn * et.x).min(sgn * etp.x).min(sgn * el.x);
        let x_base = x_root.min(x_outer - 0.006 * hs);

        // Tight spatial box around the actual pinna (excludes mislabelled jaw/neck vertices on ear_r).
        let pinna_y_min = el.y - 0.022 * hs;
        let pinna_y_max = et.y + 0.020 * hs;
        let pinna_z_min = ear_z_min - 0.020 * hs;
        let pinna_z_max = er.z + 0.018 * hs;

        // On F1 free-standing ears, use the exact topological `ear_pinna_w` mask (strictly 0.0 on
        // skull/EAR_LOOP/sulcus/ear_root, C1-feathered across sulcus_out->back, 1.0 on the pinna)
        // for zero skull crosstalk and exact rigid 3D isometry under flare & angle!
        let mut ear_soft = vec![0.0_f64; sv.len()];
        let ang_y_max = et.y + 0.032 * hs;
        let ang_z_min = ear_z_min - 0.036 * hs;
        let ang_z_max = ear_z_max + 0.026 * hs;
        let ear_soft_wide = if ctx.has_f1_ear {
            for &i in &ctx.head_verts {
                let w = ctx.ear_pinna_w[i];
                if w > 1e-5 {
                    let q = ctx.to_local(sv[i]);
                    if sgn * q.x > 0.0 {
                        ear_soft[i] = w;
                    }
                }
            }
            ear_soft.clone()
        } else {
            let mut is_ear_core = vec![false; sv.len()];
            let ear_lms = [er, et, etp, el];
            for &i in &ctx.head_verts {
                let q = ctx.to_local(sv[i]);
                if q.y >= pinna_y_min
                    && q.y <= pinna_y_max
                    && q.z >= pinna_z_min
                    && q.z <= pinna_z_max
                {
                    let near_lm = ear_lms.iter().any(|&lm| q.sub(lm).length() <= 0.008 * hs);
                    if ctx.sreg[i] == r_ear_id || near_lm {
                        ear_soft[i] = 1.0;
                        is_ear_core[i] = true;
                    }
                }
            }
            let mut next_soft = ear_soft.clone();
            for &i in &ctx.head_verts {
                if !is_ear_core[i] && ctx.adj_head[i].iter().any(|&nb| is_ear_core[nb]) {
                    let q = ctx.to_local(sv[i]);
                    if q.y >= pinna_y_min && q.y <= pinna_y_max && q.z >= pinna_z_min && q.z <= pinna_z_max {
                        next_soft[i] = 1.0;
                        is_ear_core[i] = true;
                    }
                }
            }
            ear_soft = next_soft;
            for _ in 0..4 {
                let mut tmp = ear_soft.clone();
                for &i in &ctx.head_verts {
                    if is_ear_core[i] {
                        continue;
                    }
                    let nbs = &ctx.adj_head[i];
                    if nbs.is_empty() {
                        continue;
                    }
                    let avg: f64 = nbs.iter().map(|&nb| ear_soft[nb]).sum::<f64>() / (nbs.len() as f64);
                    if avg > 1e-5 {
                        tmp[i] = avg;
                    }
                }
                ear_soft = tmp;
            }
            // Wider core + 8 diffusion passes ONLY for whole-ear rigid rotations (`5a.`) on non-F1 ears.
            let mut is_ear_wide = is_ear_core.clone();
            let mut wide = ear_soft.clone();
            for &i in &ctx.head_verts {
                if !is_ear_core[i] && ctx.adj_head[i].iter().any(|&nb| is_ear_core[nb]) {
                    let q = ctx.to_local(sv[i]);
                    if q.y >= pinna_y_min && q.y <= ang_y_max && q.z >= ang_z_min && q.z <= ang_z_max {
                        is_ear_wide[i] = true;
                        wide[i] = 1.0;
                    }
                }
            }
            for _ in 0..8 {
                let mut tmp = wide.clone();
                for &i in &ctx.head_verts {
                    if is_ear_wide[i] {
                        continue;
                    }
                    let q = ctx.to_local(sv[i]);
                    if q.y < pinna_y_min || q.y > ang_y_max || q.z < ang_z_min || q.z > ang_z_max {
                        continue;
                    }
                    let nbs = &ctx.adj_head[i];
                    if nbs.is_empty() {
                        continue;
                    }
                    let avg: f64 = nbs.iter().map(|&nb| wide[nb]).sum::<f64>() / (nbs.len() as f64);
                    if avg > 1e-5 {
                        tmp[i] = avg;
                    }
                }
                wide = tmp;
            }
            wide
        };

        // 5a. Whole-ear `ears.flare` and `ears.angle` (rigid-like pinna hinge / pitch about ear_root).
        if let Some(&dial) = regions.get(r_ear) {
            let has_flare = dial.flare.abs() > 1e-6;
            let has_angle = dial.angle.abs() > 1e-6;
            if has_flare || has_angle {
                let fl = soft_signed(dial.flare, 1.35);
                let flare_rad = if ctx.has_f1_ear {
                    if fl >= 0.0 {
                        (fl * 22.0).to_radians()
                    } else {
                        (soft_signed(dial.flare, 0.90) * 7.5).to_radians()
                    }
                } else if fl >= 0.0 {
                    (fl * 20.0).to_radians()
                } else {
                    (fl * 12.0).to_radians()
                };
                let ang_rad = if ctx.has_f1_ear {
                    soft_signed(dial.angle * 0.86, 13.5).to_radians()
                } else {
                    soft_signed(dial.angle * 0.82, 12.5).to_radians()
                };
                // On F1 free-standing ears, place BOTH the pitch pivot and vertical hinge axis
                // directly through `er` (`ear_root`), which stays fixed on the skull (`ear_pinna_w == 0`)
                // while all other ear landmarks have `ear_pinna_w == 1.0` -> exact 3D isometry!
                let piv = if ctx.has_f1_ear {
                    er
                } else {
                    Vec3::new(er.x, el.y + 0.24 * ear_h, er.z)
                };
                let hinge_z = if ctx.has_f1_ear {
                    er.z
                } else {
                    er.z + 0.008 * hs
                };
                let x_skull_floor = if ctx.has_f1_ear {
                    x_min_lm - 0.012 * hs
                } else {
                    x_min_lm - 0.009 * hs
                };

                for &i in &ctx.head_verts {
                    let es = ear_soft_wide[i];
                    if es <= 1e-5 {
                        continue;
                    }
                    let q = ctx.to_local(sv[i]);
                    let w_ear = if ctx.has_f1_ear {
                        es
                    } else {
                        if q.y < pinna_y_min
                            || q.y > ang_y_max
                            || q.z < ang_z_min
                            || q.z > ang_z_max
                            || sgn * q.x < x_min_lm - 0.018 * hs
                        {
                            continue;
                        }
                        let excl = exclude_point(q, ja, 0.0030 * hs, 0.0160 * hs)
                            * exclude_point(q, cb, 0.0030 * hs, 0.0160 * hs)
                            * exclude_point(q, bout, 0.0030 * hs, 0.0160 * hs)
                            * exclude_point(q, eout, 0.0030 * hs, 0.0160 * hs);
                        if excl <= 1e-5 {
                            continue;
                        }
                        let wy = smoothstep01((q.y - pinna_y_min) / (0.016 * hs))
                            * smoothstep01((ang_y_max - q.y) / (0.020 * hs));
                        let wz = smoothstep01((q.z - ang_z_min) / (0.020 * hs))
                            * smoothstep01((ang_z_max - q.z) / (0.018 * hs));
                        let wx = smoothstep01((sgn * q.x - (x_min_lm - 0.016 * hs)) / (0.014 * hs));
                        es * wy * wz * wx * excl
                    };
                    if w_ear <= 1e-5 {
                        continue;
                    }

                    let mut nq = q;
                    // 1) In-plane pitch angle around lateral X axis through `piv` (+ sweeps top back).
                    if has_angle {
                        let th = ang_rad * w_ear;
                        let (st, ct) = th.sin_cos();
                        let dy = nq.y - piv.y;
                        let dz = nq.z - piv.z;
                        nq.y = piv.y + dy * ct + dz * st;
                        nq.z = piv.z - dy * st + dz * ct;
                    }
                    // 2) Outward hinge flare around vertical axis through `(er.x, hinge_z)` (+ sticks out).
                    // Using uniform `w_ear` over the pinna makes flare a pure 3D isometry on the ear.
                    if has_flare {
                        let al = flare_rad * w_ear;
                        let (sa, ca) = al.sin_cos();
                        let u = sgn * (nq.x - er.x);
                        let v = hinge_z - nq.z;
                        let u_new = u * ca + v * sa;
                        let v_new = -u * sa + v * ca;
                        nq.x = er.x + sgn * u_new;
                        nq.z = hinge_z - v_new;
                        // When pinning flat (-flare), never sink the pinna into the skull.
                        if fl < 0.0 && sgn * nq.x < x_skull_floor {
                            nq.x = sgn * x_skull_floor;
                        }
                    }
                    sv[i] = ctx.to_world(nq);
                }
            }
        }

        // 5b. Ear lobe (`ear_lobe_l`, `ear_lobe_r` / group `ear_lobes`: `size`, plus scale/move).
        if let Some(&dial) = regions.get(r_lobe) {
            if !dial.is_identity() {
                let y_cut = el.y + 0.46 * ear_h;
                let s_sz = soft_factor(dial.size * dial.length, 0.48, 1.85);
                let s_w = soft_factor(dial.width, 0.45, 1.80);
                let s_d = soft_factor(dial.depth, 0.45, 1.80);
                let mv = Vec3::new(
                    soft_signed(dial.move_xyz.x, 0.007) * hs,
                    soft_signed(dial.move_xyz.y, 0.008) * hs,
                    soft_signed(dial.move_xyz.z, 0.007) * hs,
                );
                let rx = 0.032 * hs;
                let ry = (0.48 * ear_h).max(0.020 * hs);
                let rz = (0.70 * ear_d).max(0.020 * hs);

                for &i in &ctx.head_verts {
                    let es = ear_soft[i];
                    if es <= 1e-5 {
                        continue;
                    }
                    let q = ctx.to_local(sv[i]);
                    if q.y >= y_cut || q.y < pinna_y_min || q.z < pinna_z_min || q.z > pinna_z_max {
                        continue;
                    }
                    let r = (((q.x - el.x) / rx).powi(2)
                        + ((q.y - el.y) / ry).powi(2)
                        + ((q.z - el.z) / rz).powi(2))
                    .sqrt();
                    if r >= 1.0 {
                        continue;
                    }
                    let wy_top = smoothstep01((y_cut - q.y) / (0.22 * ear_h));
                    let wx = smoothstep01((sgn * q.x - (x_base - 0.018 * hs)) / (0.014 * hs));
                    let excl = exclude_point(q, er, 0.0020 * hs, 0.0090 * hs)
                        * exclude_point(q, et, 0.0025 * hs, 0.0120 * hs)
                        * exclude_point(q, etp, 0.0025 * hs, 0.0120 * hs)
                        * exclude_point(q, ja, 0.0030 * hs, 0.0150 * hs)
                        * exclude_point(q, cb, 0.0030 * hs, 0.0150 * hs);
                    let w = es * plateau_smooth(r, 0.38) * wy_top * wx * excl;
                    if w <= 1e-5 {
                        continue;
                    }
                    // +size hangs the lobe lower (-Y) and fuller (+sgn*X, +Z); -size tucks it up
                    // gently along +Y without pushing a flat ear lobe inward into the skull sulcus.
                    let d_sz = s_sz - 1.0;
                    let dy = if d_sz >= 0.0 {
                        -d_sz * 0.0125 * hs + mv.y
                    } else {
                        -d_sz * 0.010 * hs + mv.y
                    };
                    let dx_sz = if d_sz >= 0.0 { d_sz * 0.0032 } else { 0.0 };
                    let dz_sz = if d_sz >= 0.0 { d_sz * 0.0032 } else { d_sz * 0.0015 };
                    let dx = sgn * (dx_sz + (s_w - 1.0) * 0.008) * hs + mv.x;
                    let dz = (dz_sz + (s_d - 1.0) * 0.008) * hs + mv.z;
                    let nq = Vec3::new(q.x + dx * w, q.y + dy * w, q.z + dz * w);
                    sv[i] = ctx.to_world(nq);
                }
            }
        }

        // 5c. Ear tip (`ear_tip_l`, `ear_tip_r` / group `ear_tips`: `point`, plus `size`/`move`).
        // Built from the helix rim of the upper third of the pinna (not just the tip's 2 vertices)
        // while keeping the fixed point layout required by shape keys.
        if let Some(&dial) = regions.get(r_tip) {
            if !dial.is_identity() {
                let pt = soft_signed(dial.point, 1.35);
                let s_sz = soft_factor(dial.size, 0.45, 1.85);
                let mv = Vec3::new(
                    soft_signed(dial.move_xyz.x, 0.008) * hs,
                    soft_signed(dial.move_xyz.y, 0.008) * hs,
                    soft_signed(dial.move_xyz.z, 0.008) * hs,
                );
                let y_cut = el.y + 0.50 * ear_h;
                let apex = Vec3::new(
                    0.75 * etp.x + 0.25 * et.x,
                    0.72 * etp.y + 0.28 * et.y,
                    0.78 * etp.z + 0.22 * et.z,
                );
                let tip_dir = Vec3::new(0.38 * sgn, 0.63, -0.68).normalize();
                let perp_yz = Vec3::new(0.0, 0.68, 0.63).normalize();
                let rx_rim = 0.042 * hs;
                let r_perp_lim = (0.64 * ear_h).max(0.025 * hs);
                let r_along_lim = (0.70 * ear_h).max(0.028 * hs);

                for &i in &ctx.head_verts {
                    let es = ear_soft[i];
                    if es <= 1e-5 {
                        continue;
                    }
                    let q = ctx.to_local(sv[i]);
                    if q.y <= y_cut
                        || q.y > pinna_y_max + 0.010 * hs
                        || q.z < pinna_z_min - 0.010 * hs
                        || q.z > pinna_z_max
                        || sgn * q.x < x_base - 0.020 * hs
                    {
                        continue;
                    }
                    let wy = smoothstep01((q.y - y_cut) / (0.24 * ear_h));
                    // Keep `wx = 1.0` across both front and back of the upper helix cartilage so
                    // the outer rim never shears past its own posterior face; fade only in the sulcus.
                    let wx = smoothstep01((sgn * q.x - (x_base - 0.020 * hs)) / (0.014 * hs));
                    let wz = smoothstep01((er.z + 0.010 * hs - q.z) / (0.016 * hs));
                    let excl = exclude_point(q, el, 0.0025 * hs, 0.0140 * hs)
                        * exclude_point(q, er, 0.0025 * hs, 0.0120 * hs)
                        * exclude_point(q, ja, 0.0030 * hs, 0.0160 * hs)
                        * exclude_point(q, cb, 0.0030 * hs, 0.0160 * hs)
                        * exclude_point(q, bout, 0.0030 * hs, 0.0160 * hs)
                        * exclude_point(q, eout, 0.0030 * hs, 0.0160 * hs);
                    let gate = es * wy * wx * wz * excl;
                    if gate <= 1e-5 {
                        continue;
                    }

                    let rel = q.sub(apex);
                    let d_perp = rel.dot(perp_yz);
                    let d_along = rel.dot(tip_dir);
                    let dx_rel = (q.x - apex.x).abs();
                    let r_broad = ((d_perp / r_perp_lim).powi(2)
                        + (d_along.min(0.0) / r_along_lim).powi(2)
                        + (dx_rel / rx_rim).powi(2))
                    .sqrt();
                    if r_broad >= 1.0 {
                        continue;
                    }
                    let w_broad = plateau_smooth(r_broad, 0.25) * gate;
                    let w_peak = plateau_smooth(r_broad, 0.0).powf(1.35) * gate;
                    if w_broad <= 1e-5 {
                        continue;
                    }

                    let mut disp = mv.scale(w_broad);
                    if (s_sz - 1.0).abs() > 1e-6 {
                        disp = disp.add(tip_dir.scale((s_sz - 1.0) * 0.014 * hs * w_broad));
                    }
                    if pt > 0.0 {
                        // Sweep the entire upper-third helix rim upward/backward/outward into a
                        // smooth triangular blade, gently tapering perpendicular to `tip_dir`.
                        let ext = (0.012 * w_broad + 0.008 * w_peak) * pt * hs;
                        let pinch_k = 0.08 * (pt / 1.5).clamp(0.0, 1.0) * w_broad * (1.0 - 0.55 * w_peak);
                        disp = disp.add(tip_dir.scale(ext)).sub(perp_yz.scale(d_perp * pinch_k));
                    } else if pt < 0.0 {
                        // Round / blunt the posterosuperior apex gently inward without collapsing
                        // the upper helix onto the retroauricular sulcus.
                        let pt_neg = soft_signed(dial.point, 0.70);
                        let ext = (0.0028 * w_broad + 0.0038 * w_peak) * pt_neg * hs;
                        disp = disp.add(tip_dir.scale(ext));
                    }
                    let nq = q.add(disp);
                    sv[i] = ctx.to_world(nq);
                }
            }
        }
    }
}

/// Group 6: Forehead (`forehead`: `length`, plus `size`, `width`, `depth`, `move`).
fn apply_forehead_dials(
    ctx: &FaceCtx,
    sv: &mut [Vec3],
    regions: &BTreeMap<String, RegionDial>,
) {
    let Some(&dial) = regions.get("forehead") else { return; };
    if dial.is_identity() {
        return;
    }

    let hs = ctx.hs;
    let ft = ctx.lm("forehead_top");
    let bil = ctx.lm("brow_inner_l");
    let bml = ctx.lm("brow_mid_l");
    let bol = ctx.lm("brow_outer_l");
    let bir = ctx.lm("brow_inner_r");
    let bmr = ctx.lm("brow_mid_r");
    let bor = ctx.lm("brow_outer_r");
    let nr = ctx.lm("nose_root");
    let etl = ctx.lm("ear_top_l");
    let etr = ctx.lm("ear_top_r");
    let etpl = ctx.lm("ear_tip_l");
    let etpr = ctx.lm("ear_tip_r");

    // Piecewise-linear bilateral brow ceiling so the forehead region starts strictly above all
    // six brow landmarks with 0.00 mm brow cross-talk.
    let brow_arch_y = |x: f64| -> f64 {
        let (bi, bm, bo, sgn) = if x >= 0.0 {
            (bil, bml, bol, 1.0_f64)
        } else {
            (bir, bmr, bor, -1.0_f64)
        };
        let ax = sgn * x;
        let x0 = sgn * bi.x;
        let x1 = sgn * bm.x;
        let x2 = sgn * bo.x;
        if ax <= x0 {
            bi.y
        } else if ax <= x1 {
            let t = ((ax - x0) / (x1 - x0).max(1e-5)).clamp(0.0, 1.0);
            bi.y + t * (bm.y - bi.y)
        } else if ax <= x2 {
            let t = ((ax - x1) / (x2 - x1).max(1e-5)).clamp(0.0, 1.0);
            bm.y + t * (bo.y - bm.y)
        } else {
            bo.y
        }
    };

    let y_brow_ref = 0.5 * (bml.y + bmr.y);
    let ear_z_ref = 0.5 * (etl.z + etr.z);
    let z_back_cut = ear_z_ref - 0.070 * hs;
    let z_front_full = ear_z_ref + 0.025 * hs;

    let s_len = soft_factor(dial.size * dial.length, 0.42, 1.85);
    let s_dep = soft_factor(dial.depth, 0.45, 1.85);
    let s_w = soft_factor(dial.width, 0.45, 1.85);
    let mv = Vec3::new(
        soft_signed(dial.move_xyz.x, 0.010) * hs,
        soft_signed(dial.move_xyz.y, 0.012) * hs,
        soft_signed(dial.move_xyz.z, 0.010) * hs,
    );

    let min_y_above = y_brow_ref + 0.010 * hs;

    for &i in &ctx.head_verts {
        let q = ctx.to_local(sv[i]);
        let y_bot_cut = brow_arch_y(q.x) + 0.0020 * hs;
        if q.y <= y_bot_cut || q.z <= z_back_cut {
            continue;
        }
        let wy = smoothstep01((q.y - y_bot_cut) / (0.014 * hs));
        let wz = smoothstep01((q.z - z_back_cut) / (z_front_full - z_back_cut).max(0.020 * hs));
        let excl = exclude_point(q, bil, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, bml, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, bol, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, bir, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, bmr, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, bor, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, nr, 0.0025 * hs, 0.0120 * hs)
            * exclude_point(q, etl, 0.0030 * hs, 0.0160 * hs)
            * exclude_point(q, etr, 0.0030 * hs, 0.0160 * hs)
            * exclude_point(q, etpl, 0.0030 * hs, 0.0160 * hs)
            * exclude_point(q, etpr, 0.0030 * hs, 0.0160 * hs);
        let w = wy * wz * excl;
        if w <= 1e-5 {
            continue;
        }

        // Smoothly stretch/compress frontal & crown height above the brows, with gentle
        // anterior verticality so high foreheads stand tall and low foreheads slope back.
        let h_above = (q.y - y_brow_ref).max(0.0);
        let dy_len = h_above * (s_len - 1.0) * 0.52;
        let w_front = smoothstep01((q.z - ear_z_ref) / (ft.z - ear_z_ref).max(0.030 * hs));
        let dz_len = (s_len - 1.0) * 0.006 * hs * w_front;
        let dz_dep = (s_dep - 1.0) * 0.016 * hs * w_front;

        let mut nq = Vec3::new(
            q.x * (1.0 + 0.35 * (s_w - 1.0) * w) + mv.x * w,
            q.y + (dy_len + mv.y) * w,
            q.z + (dz_len + dz_dep + mv.z) * w,
        );
        if q.y > min_y_above {
            nq.y = nq.y.max(y_bot_cut + 0.002 * hs);
        }
        sv[i] = ctx.to_world(nq);
    }
}

/// Fast exact segment-triangle intersection test (strictly interior to segment and triangle).
#[inline]
fn seg_tri_cross(p: Vec3, q: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let d = q.sub(p);
    let e1 = b.sub(a);
    let e2 = c.sub(a);
    let h = d.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = p.sub(a);
    let u = inv * s.dot(h);
    if u <= 1e-5 || u >= 1.0 - 1e-5 {
        return false;
    }
    let qv = s.cross(e1);
    let v = inv * d.dot(qv);
    if v <= 1e-5 || u + v >= 1.0 - 1e-5 {
        return false;
    }
    let t = inv * e2.dot(qv);
    t > 1e-5 && t < 1.0 - 1e-5
}

/// True when two vertex-disjoint triangles intersect cleanly.
#[inline]
fn tris_cross(verts: &[Vec3], t0: [usize; 3], t1: [usize; 3]) -> bool {
    let a0 = verts[t0[0]];
    let b0 = verts[t0[1]];
    let c0 = verts[t0[2]];
    let a1 = verts[t1[0]];
    let b1 = verts[t1[1]];
    let c1 = verts[t1[2]];
    seg_tri_cross(a0, b0, a1, b1, c1)
        || seg_tri_cross(b0, c0, a1, b1, c1)
        || seg_tri_cross(c0, a0, a1, b1, c1)
        || seg_tri_cross(a1, b1, a0, b0, c0)
        || seg_tri_cross(b1, c1, a0, b0, c0)
        || seg_tri_cross(c1, a1, a0, b0, c0)
}

/// Ultra-fast 2D flat-grid + local-subset guard (~1–2 ms total, zero HashMap allocations):
/// detects and smoothly separates any non-adjacent head triangle crossings when multiple
/// face dials combine, returning true if any vertex was adjusted.
fn resolve_head_self_intersections(
    ctx: &FaceCtx,
    sv_pre: &[Vec3],
    sv: &mut [Vec3],
    max_iters: usize,
    allow_damp: bool,
) -> bool {
    let n = sv.len();
    let nt = ctx.head_tris.len();
    if nt == 0 {
        return false;
    }
    let mut moved = vec![false; n];
    for &i in &ctx.head_verts {
        if sv[i].sub(sv_pre[i]).length_sq() > 1e-12 {
            moved[i] = true;
        }
    }

    // Precompute recessed eye-pocket / mouth-slit vertex mask once (O(N), zero string lookups).
    let eye_l = ctx.lm("eye_upper_lid_l");
    let eye_r = ctx.lm("eye_upper_lid_r");
    let lu = ctx.lm("lip_upper");
    let ll = ctx.lm("lip_lower");
    let r_eye_sq = (0.014 * ctx.hs).powi(2);
    let mouth_z_cut = lu.z.min(ll.z) - 0.003 * ctx.hs;
    let mut in_pocket = vec![false; n];
    for &vi in &ctx.head_verts {
        let q = ctx.to_local(sv_pre[vi]);
        let near_el = q.sub(eye_l).length_sq() < r_eye_sq && q.z < eye_l.z - 0.001 * ctx.hs;
        let near_er = q.sub(eye_r).length_sq() < r_eye_sq && q.z < eye_r.z - 0.001 * ctx.hs;
        let near_m = q.x.abs() < 0.032 * ctx.hs
            && q.y >= ll.y - 0.007 * ctx.hs
            && q.y <= lu.y + 0.007 * ctx.hs
            && q.z <= mouth_z_cut;
        if near_el || near_er || near_m {
            in_pocket[vi] = true;
        }
    }

    // Helper: 2D (X, Y) flat CSR grid sweep over a subset of triangle indices (`~0.4 ms` for 15k tris).
    const G: usize = 24;
    const NC: usize = G * G;
    let mut aabbs: Vec<[f64; 6]> = vec![[0.0; 6]; nt];
    let mut counts = vec![0usize; NC];
    let mut offsets = vec![0usize; NC + 1];
    let mut cursor = vec![0usize; NC];
    let mut entries: Vec<usize> = Vec::with_capacity(nt * 2);

    let mut grid_hits = |verts: &[Vec3], tri_ids: &[usize], aabbs: &mut [[f64; 6]], out: &mut Vec<(usize, usize)>| {
        out.clear();
        if tri_ids.len() < 2 {
            return;
        }
        let (mut gx0, mut gx1) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut gy0, mut gy1) = (f64::INFINITY, f64::NEG_INFINITY);
        for &ti in tri_ids {
            let [a, b, c] = ctx.head_tris[ti];
            let (pa, pb, pc) = (verts[a], verts[b], verts[c]);
            let x0 = pa.x.min(pb.x).min(pc.x);
            let x1 = pa.x.max(pb.x).max(pc.x);
            let y0 = pa.y.min(pb.y).min(pc.y);
            let y1 = pa.y.max(pb.y).max(pc.y);
            let z0 = pa.z.min(pb.z).min(pc.z);
            let z1 = pa.z.max(pb.z).max(pc.z);
            aabbs[ti] = [x0, x1, y0, y1, z0, z1];
            if x0 < gx0 { gx0 = x0; }
            if x1 > gx1 { gx1 = x1; }
            if y0 < gy0 { gy0 = y0; }
            if y1 > gy1 { gy1 = y1; }
        }
        let inv_dx = (G as f64) / (gx1 - gx0).max(1e-6);
        let inv_dy = (G as f64) / (gy1 - gy0).max(1e-6);
        counts.fill(0);
        for &ti in tri_ids {
            let bb = aabbs[ti];
            let ix0 = (((bb[0] - gx0) * inv_dx).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            let ix1 = (((bb[1] - gx0) * inv_dx).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            let iy0 = (((bb[2] - gy0) * inv_dy).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            let iy1 = (((bb[3] - gy0) * inv_dy).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            for iy in iy0..=iy1 {
                let row = iy * G;
                for ix in ix0..=ix1 {
                    counts[row + ix] += 1;
                }
            }
        }
        let mut total = 0usize;
        for c in 0..NC {
            offsets[c] = total;
            cursor[c] = total;
            total += counts[c];
        }
        offsets[NC] = total;
        entries.resize(total, 0);
        for &ti in tri_ids {
            let bb = aabbs[ti];
            let ix0 = (((bb[0] - gx0) * inv_dx).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            let ix1 = (((bb[1] - gx0) * inv_dx).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            let iy0 = (((bb[2] - gy0) * inv_dy).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            let iy1 = (((bb[3] - gy0) * inv_dy).floor() as isize).clamp(0, (G - 1) as isize) as usize;
            for iy in iy0..=iy1 {
                let row = iy * G;
                for ix in ix0..=ix1 {
                    let pos = cursor[row + ix];
                    entries[pos] = ti;
                    cursor[row + ix] = pos + 1;
                }
            }
        }
        for c in 0..NC {
            let s = offsets[c];
            let e = offsets[c + 1];
            if e <= s + 1 {
                continue;
            }
            for a_i in s..e {
                let ti = entries[a_i];
                let b0 = aabbs[ti];
                let t0 = ctx.head_tris[ti];
                for b_i in (a_i + 1)..e {
                    let tj = entries[b_i];
                    if ti == tj {
                        continue;
                    }
                    let b1 = aabbs[tj];
                    if b0[1] < b1[0] || b1[1] < b0[0]
                        || b0[3] < b1[2] || b1[3] < b0[2]
                        || b0[5] < b1[4] || b1[5] < b0[4]
                    {
                        continue;
                    }
                    let t1 = ctx.head_tris[tj];
                    if t0[0] == t1[0]
                        || t0[0] == t1[1]
                        || t0[0] == t1[2]
                        || t0[1] == t1[0]
                        || t0[1] == t1[1]
                        || t0[1] == t1[2]
                        || t0[2] == t1[0]
                        || t0[2] == t1[1]
                        || t0[2] == t1[2]
                    {
                        continue;
                    }
                    if tris_cross(verts, t0, t1) {
                        out.push(if ti < tj { (ti, tj) } else { (tj, ti) });
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    };

    // Fast pre-check ONLY on the ~300 recessed-pocket triangles (`~0.05 ms`).
    let pocket_tris: Vec<usize> = (0..nt)
        .filter(|&ti| ctx.head_tris[ti].iter().all(|&v| in_pocket[v]))
        .collect();
    let mut hits = Vec::new();
    grid_hits(sv_pre, &pocket_tris, &mut aabbs, &mut hits);
    let mut pre_bad = vec![false; n];
    for &(ti, tj) in &hits {
        for &v in &ctx.head_tris[ti] {
            pre_bad[v] = true;
        }
        for &v in &ctx.head_tris[tj] {
            pre_bad[v] = true;
        }
    }
    // Clean-skin triangle list: only exclude triangles whose vertices are ALL part of a
    // preexisting deep-pocket overlap (never throwing away a 1-ring halo onto outer eyelids/lips).
    let clean_tris: Vec<usize> = (0..nt)
        .filter(|&ti| !ctx.head_tris[ti].iter().all(|&v| pre_bad[v]))
        .collect();

    // First full-head check (`~0.4 ms`); exit immediately if 0 crossings!
    grid_hits(sv, &clean_tris, &mut aabbs, &mut hits);
    if hits.is_empty() {
        return false;
    }

    // Build a compact local subset of `clean_tris` within 14 mm of any initial hit (`~150–400` tris)
    // so inner separation iterations run in `< 0.05 ms` each!
    let mut hit_boxes: Vec<[f64; 6]> = Vec::with_capacity(hits.len());
    let pad = 0.014 * ctx.hs;
    for &(ti, tj) in &hits {
        let b0 = aabbs[ti];
        let b1 = aabbs[tj];
        hit_boxes.push([
            b0[0].min(b1[0]) - pad,
            b0[1].max(b1[1]) + pad,
            b0[2].min(b1[2]) - pad,
            b0[3].max(b1[3]) + pad,
            b0[4].min(b1[4]) - pad,
            b0[5].max(b1[5]) + pad,
        ]);
    }
    let mut local_tris: Vec<usize> = clean_tris
        .iter()
        .copied()
        .filter(|&ti| {
            let bb = aabbs[ti];
            hit_boxes.iter().any(|hb| {
                bb[1] >= hb[0] && hb[1] >= bb[0]
                    && bb[3] >= hb[2] && hb[3] >= bb[2]
                    && bb[5] >= hb[4] && hb[5] >= bb[4]
            })
        })
        .collect();

    // Check which of those initial hits were ALREADY crossed in `sv_pre` (from coarse cage dials).
    let mut pre_hits = Vec::new();
    grid_hits(sv_pre, &local_tris, &mut aabbs, &mut pre_hits);
    let mut pre_non_pocket_tri = vec![false; nt];
    for &(ti, tj) in &pre_hits {
        pre_non_pocket_tri[ti] = true;
        pre_non_pocket_tri[tj] = true;
    }

    // Precompute smooth per-vertex outward normals on `sv_pre` for normal-gated geodesic feathering:
    // spreads separation smoothly across flat/curved skin (~4 hops) while stopping dead at sharp rims
    // (eyelid margin, lip cleft, ear helix edge).
    let mut vnorm = vec![Vec3::ZERO; n];
    for (ti, &[a, b, c]) in ctx.head_tris.iter().enumerate() {
        let tn = ctx.base_tri_norms[ti];
        vnorm[a] = vnorm[a].add(tn);
        vnorm[b] = vnorm[b].add(tn);
        vnorm[c] = vnorm[c].add(tn);
    }
    for &v in &ctx.head_verts {
        let l = vnorm[v].length();
        if l > 1e-12 {
            vnorm[v] = vnorm[v].scale(1.0 / l);
        }
    }

    let mut any_changed = false;
    let mut is_bad = vec![false; n];
    let mut bad_list = Vec::new();
    let mut push_acc = vec![Vec3::ZERO; n];
    let mut push_cnt = vec![0u32; n];
    let mut push_wrap_ear = vec![false; n];
    let mut pushed_list = Vec::new();
    let mut field_vec = vec![Vec3::ZERO; n];
    let mut field_w = vec![0.0_f64; n];
    let mut field_mark = vec![false; n];
    let mut field_nodes: Vec<usize> = Vec::new();
    let mut next_vec = vec![Vec3::ZERO; n];
    let mut next_w = vec![0.0_f64; n];

    for iter in 0..max_iters {
        if iter > 0 {
            grid_hits(sv, &local_tris, &mut aabbs, &mut hits);
        }
        if hits.is_empty() {
            // Re-verify full head once before exiting, in case feathering nudged an outer neighbor.
            grid_hits(sv, &clean_tris, &mut aabbs, &mut hits);
            if hits.is_empty() {
                break;
            }
            for &(ti, tj) in &hits {
                if !local_tris.contains(&ti) {
                    local_tris.push(ti);
                }
                if !local_tris.contains(&tj) {
                    local_tris.push(tj);
                }
            }
        }
        bad_list.clear();
        pushed_list.clear();
        for &(ti, tj) in &hits {
            let t0 = ctx.head_tris[ti];
            let t1 = ctx.head_tris[tj];
            let any_moved = t0.iter().any(|&v| moved[v]) || t1.iter().any(|&v| moved[v]);
            let pre_crossed = pre_non_pocket_tri[ti] && pre_non_pocket_tri[tj];
            if allow_damp && any_moved && !pre_crossed && iter < 5 {
                for &v in t0.iter().chain(t1.iter()) {
                    if moved[v] && sv_pre[v].y >= ctx.neck_cut_y && !is_bad[v] {
                        is_bad[v] = true;
                        bad_list.push(v);
                    }
                }
            }
            if !allow_damp || iter >= 2 || !any_moved || pre_crossed {
                let (ear0_l, ear1_l, ear0_r, ear1_r) = if ctx.has_f1_ear {
                    let is_el = |v: usize| ctx.ear_pinna_w[v] > 0.25 && ctx.to_local(sv[v]).x > 0.0;
                    let is_er = |v: usize| ctx.ear_pinna_w[v] > 0.25 && ctx.to_local(sv[v]).x < 0.0;
                    (
                        t0.iter().filter(|&&v| is_el(v)).count(),
                        t1.iter().filter(|&&v| is_el(v)).count(),
                        t0.iter().filter(|&&v| is_er(v)).count(),
                        t1.iter().filter(|&&v| is_er(v)).count(),
                    )
                } else {
                    (
                        t0.iter().filter(|&&v| ctx.sreg[v] == ctx.r_ear_l).count(),
                        t1.iter().filter(|&&v| ctx.sreg[v] == ctx.r_ear_l).count(),
                        t0.iter().filter(|&&v| ctx.sreg[v] == ctx.r_ear_r).count(),
                        t1.iter().filter(|&&v| ctx.sreg[v] == ctx.r_ear_r).count(),
                    )
                };
                let step = if !allow_damp || iter >= 8 { 0.00125 } else { 0.00095 };
                let mut is_ear_skull = false;
                let (u0, u1) = if ear0_l != ear1_l && (ear0_l == 0 || ear1_l == 0 || ear0_l.abs_diff(ear1_l) >= 2) {
                    // Left ear vs skull/neck: ear always separates laterally (+ex).
                    is_ear_skull = true;
                    let s = if ear0_l > ear1_l { 1.0 } else { -1.0 };
                    (ctx.ex.scale(s * 0.0013), ctx.ex.scale(-s * 0.00045))
                } else if ear0_r != ear1_r && (ear0_r == 0 || ear1_r == 0 || ear0_r.abs_diff(ear1_r) >= 2) {
                    // Right ear vs skull/neck: ear always separates laterally (-ex).
                    is_ear_skull = true;
                    let s = if ear0_r > ear1_r { -1.0 } else { 1.0 };
                    (ctx.ex.scale(s * 0.0013), ctx.ex.scale(-s * 0.00045))
                } else {
                    // Separate along the pre-dial centroid direction (c0_pre - c1_pre) when clean in
                    // sv_pre, or along opposing outward normals (-un0, -un1) if already touching in sv_pre.
                    let n0 = sv[t0[1]].sub(sv[t0[0]]).cross(sv[t0[2]].sub(sv[t0[0]]));
                    let n1 = sv[t1[1]].sub(sv[t1[0]]).cross(sv[t1[2]].sub(sv[t1[0]]));
                    let un0 = n0.normalize();
                    let un1 = n1.normalize();
                    if pre_crossed && un0.dot(un1) < 0.25 {
                        (un0.scale(-step), un1.scale(-step))
                    } else {
                        let c0p = sv_pre[t0[0]].add(sv_pre[t0[1]]).add(sv_pre[t0[2]]).scale(1.0 / 3.0);
                        let c1p = sv_pre[t1[0]].add(sv_pre[t1[1]]).add(sv_pre[t1[2]]).scale(1.0 / 3.0);
                        let sep_p = c0p.sub(c1p);
                        let sp = sep_p.length();
                        let d0 = if sp > 1e-6 {
                            sep_p.scale(1.0 / sp)
                        } else {
                            un0.scale(-1.0)
                        };
                        (d0.scale(step), d0.scale(-step))
                    }
                };
                for &v in &t0 {
                    if push_cnt[v] == 0 {
                        pushed_list.push(v);
                    }
                    push_acc[v] = push_acc[v].add(u0);
                    push_cnt[v] += 1;
                    if is_ear_skull && (ctx.sreg[v] == ctx.r_ear_l || ctx.sreg[v] == ctx.r_ear_r) {
                        push_wrap_ear[v] = true;
                    }
                }
                for &v in &t1 {
                    if push_cnt[v] == 0 {
                        pushed_list.push(v);
                    }
                    push_acc[v] = push_acc[v].add(u1);
                    push_cnt[v] += 1;
                    if is_ear_skull && (ctx.sreg[v] == ctx.r_ear_l || ctx.sreg[v] == ctx.r_ear_r) {
                        push_wrap_ear[v] = true;
                    }
                }
            }
        }
        if bad_list.is_empty() && pushed_list.is_empty() {
            break;
        }
        any_changed = true;

        // 1. Smoothly diffuse fine-dial damping across normal-compatible neighbors (4 hops).
        if !bad_list.is_empty() {
            field_nodes.clear();
            for &v in &bad_list {
                field_w[v] = 1.0;
                field_mark[v] = true;
                field_nodes.push(v);
            }
            for _ in 0..4 {
                let cur_len = field_nodes.len();
                for k in 0..cur_len {
                    let u = field_nodes[k];
                    let nu = vnorm[u];
                    for &nb in &ctx.adj_head[u] {
                        if moved[nb]
                            && sv_pre[nb].y >= ctx.neck_cut_y
                            && !field_mark[nb]
                            && nu.dot(vnorm[nb]) > 0.45
                        {
                            field_mark[nb] = true;
                            field_nodes.push(nb);
                        }
                    }
                }
                for &u in &field_nodes {
                    if is_bad[u] {
                        next_w[u] = 1.0;
                        continue;
                    }
                    let nu = vnorm[u];
                    let mut sum = field_w[u];
                    let mut wsum = 1.0;
                    for &nb in &ctx.adj_head[u] {
                        let c = nu.dot(vnorm[nb]);
                        if c > 0.45 {
                            let ew = c * c;
                            sum += field_w[nb] * ew;
                            wsum += ew;
                        }
                    }
                    next_w[u] = sum / wsum;
                }
                for &u in &field_nodes {
                    field_w[u] = next_w[u];
                    next_w[u] = 0.0;
                }
            }
            for &u in &field_nodes {
                let w = field_w[u];
                if moved[u] && w > 1e-4 {
                    let dv = sv[u].sub(sv_pre[u]);
                    sv[u] = sv_pre[u].add(dv.scale(1.0 - 0.26 * w));
                }
                field_w[u] = 0.0;
                field_mark[u] = false;
            }
            for &v in &bad_list {
                is_bad[v] = false;
            }
        }

        // 2. Smoothly diffuse shell retraction across normal-compatible neighbors (4 hops):
        // keeps separated domes gentle (< 10° tilt) so `polish_head_surface` never fights them.
        if !pushed_list.is_empty() {
            field_nodes.clear();
            for &v in &pushed_list {
                let dp = push_acc[v].scale(1.0 / (push_cnt[v] as f64));
                let l = dp.length();
                let capped = if l > 0.0012 { dp.scale(0.0012 / l) } else { dp };
                field_vec[v] = capped;
                field_mark[v] = true;
                field_nodes.push(v);
            }
            for _ in 0..4 {
                let cur_len = field_nodes.len();
                for k in 0..cur_len {
                    let u = field_nodes[k];
                    let nu = vnorm[u];
                    let ru = ctx.sreg[u];
                    let u_ear = push_wrap_ear[u] && (ru == ctx.r_ear_l || ru == ctx.r_ear_r);
                    for &nb in &ctx.adj_head[u] {
                        let same_ear = u_ear && ctx.sreg[nb] == ru;
                        if sv_pre[nb].y >= ctx.neck_cut_y
                            && !field_mark[nb]
                            && (same_ear || nu.dot(vnorm[nb]) > 0.45)
                        {
                            field_mark[nb] = true;
                            if same_ear {
                                push_wrap_ear[nb] = true;
                            }
                            field_nodes.push(nb);
                        }
                    }
                }
                for &u in &field_nodes {
                    if push_cnt[u] > 0 {
                        next_vec[u] = field_vec[u];
                        continue;
                    }
                    let nu = vnorm[u];
                    let ru = ctx.sreg[u];
                    let u_ear = push_wrap_ear[u] && (ru == ctx.r_ear_l || ru == ctx.r_ear_r);
                    let mut sum = field_vec[u];
                    let mut wsum = 1.0;
                    for &nb in &ctx.adj_head[u] {
                        let same_ear = u_ear && ctx.sreg[nb] == ru;
                        let c = nu.dot(vnorm[nb]);
                        if same_ear || c > 0.45 {
                            let ew = if same_ear { 0.85 } else { c * c };
                            sum = sum.add(field_vec[nb].scale(ew));
                            wsum += ew;
                        }
                    }
                    next_vec[u] = sum.scale(1.0 / wsum);
                }
                for &u in &field_nodes {
                    field_vec[u] = next_vec[u];
                    next_vec[u] = Vec3::ZERO;
                }
            }
            for &u in &field_nodes {
                let dp = field_vec[u];
                let l = dp.length();
                if l > 1e-8 && sv_pre[u].y >= ctx.neck_cut_y {
                    let capped = if l > 0.0014 { dp.scale(0.0014 / l) } else { dp };
                    sv[u] = sv[u].add(capped);
                }
                field_vec[u] = Vec3::ZERO;
                field_mark[u] = false;
                push_wrap_ear[u] = false;
            }
            for &v in &pushed_list {
                push_acc[v] = Vec3::ZERO;
                push_cnt[v] = 0;
            }
        }
    }
    any_changed
}

/// Count distinct logical face feature groups active in `regions`.
/// A single bilateral group (e.g. `eyes`, `brows`, `ears`, or `lips.fullness` alone) counts as 1
/// so single-gene sheets and cross-talk measurements receive zero mix damping.
pub fn active_face_group_count(regions: &BTreeMap<String, RegionDial>) -> usize {
    let mut groups: HashSet<&str> = HashSet::new();
    for (name, d) in regions {
        if d.is_identity() {
            continue;
        }
        let g = match name.as_str() {
            "eye_l" | "eye_r" => "eyes",
            "brow_l" | "brow_r" => "brows",
            "cheekbone_l" | "cheekbone_r" => "cheekbones",
            "nostril_l" | "nostril_r" => "nostrils",
            "mouth_corner_l" | "mouth_corner_r" => "mouth_corners",
            "ear_l" | "ear_r" => "ears",
            "ear_lobe_l" | "ear_lobe_r" => "ear_lobes",
            "ear_tip_l" | "ear_tip_r" => "ear_tips",
            "lip_upper" | "lip_lower" => "lips",
            other => other,
        };
        groups.insert(g);
    }
    groups.len()
}

/// Return true when `regions` has a multi-dial face combination where features meet/collide
/// (either `>= 3` active face groups, or `2` bordering/overlapping face groups). Non-touching
/// pairs such as `nose` + `ears` return `false` so Slice 68 non-touching region additivity holds.
pub fn has_face_mix_collision(regions: &BTreeMap<String, RegionDial>) -> bool {
    let mut groups: Vec<&str> = Vec::new();
    for (name, d) in regions {
        if d.is_identity() {
            continue;
        }
        let g = match name.as_str() {
            "eye_l" | "eye_r" => "eyes",
            "brow_l" | "brow_r" => "brows",
            "cheekbone_l" | "cheekbone_r" => "cheekbones",
            "nostril_l" | "nostril_r" => "nostrils",
            "mouth_corner_l" | "mouth_corner_r" => "mouth_corners",
            "ear_l" | "ear_r" => "ears",
            "ear_lobe_l" | "ear_lobe_r" => "ear_lobes",
            "ear_tip_l" | "ear_tip_r" => "ear_tips",
            "lip_upper" | "lip_lower" => "lips",
            "head" | "nose" | "nose_bridge" | "nose_tip" | "mouth" | "chin" | "jaw"
            | "forehead" => name.as_str(),
            _ => continue,
        };
        if !groups.contains(&g) {
            groups.push(g);
        }
    }
    if groups.len() < 2 {
        return false;
    }
    if groups.len() >= 3 || groups.contains(&"head") {
        return true;
    }
    let (a, b) = (groups[0], groups[1]);
    let borders = |x: &str, y: &str| -> bool {
        matches!(
            (x, y),
            ("eyes", "brows" | "cheekbones" | "nose" | "nose_bridge")
                | ("brows", "forehead" | "nose" | "nose_bridge")
                | (
                    "nose",
                    "nose_bridge" | "nose_tip" | "nostrils" | "mouth" | "lips" | "cheekbones"
                )
                | ("nose_bridge", "nose_tip" | "nostrils")
                | ("nose_tip", "nostrils" | "mouth" | "lips")
                | ("nostrils", "mouth" | "lips" | "mouth_corners" | "cheekbones")
                | ("mouth", "lips" | "mouth_corners" | "chin" | "jaw" | "cheekbones")
                | ("lips", "mouth_corners" | "chin" | "jaw")
                | ("mouth_corners", "chin" | "jaw" | "cheekbones")
                | ("chin", "jaw")
                | ("jaw", "cheekbones" | "ears" | "ear_lobes")
                | ("ears", "ear_lobes" | "ear_tips")
                | ("ear_lobes", "ear_tips")
        )
    };
    borders(a, b) || borders(b, a)
}

/// Damp a single `RegionDial` smoothly toward identity by factor `g` in `0..=1`.
#[inline]
fn damp_dial(d: &mut RegionDial, g: f64) {
    let g = g.clamp(0.0, 1.0);
    d.size = 1.0 + (d.size - 1.0) * g;
    d.width = 1.0 + (d.width - 1.0) * g;
    d.length = 1.0 + (d.length - 1.0) * g;
    d.depth = 1.0 + (d.depth - 1.0) * g;
    d.girth = 1.0 + (d.girth - 1.0) * g;
    d.fullness = 1.0 + (d.fullness - 1.0) * g;
    d.move_xyz = d.move_xyz.scale(g);
    d.angle *= g;
    d.curve *= g;
    d.square *= g;
    d.fold *= g;
    d.point *= g;
    d.flare *= g;
}

/// Layer 1 of the Mix Look Guard: when multiple face dials meet in the same anatomical zone,
/// smoothly damp competing dials toward each other (as the bust dials damp each other) so
/// eye openings stay smooth, brows never crease, noses stay untwisted, lips stay closed and
/// balanced, and stacked skull/ear extremes stay within real human proportions.
pub(crate) fn damp_face_mix_dials(regions: &BTreeMap<String, RegionDial>) -> BTreeMap<String, RegionDial> {
    let mut out = regions.clone();
    if active_face_group_count(regions) < 2 {
        return out;
    }

    // 1. Eye / Brow / Cheekbone collision zone (per side).
    let fh_len = out.get("forehead").map(|d| d.length).unwrap_or(1.0);
    for (ek, bk, ck) in [
        ("eye_l", "brow_l", "cheekbone_l"),
        ("eye_r", "brow_r", "cheekbone_r"),
    ] {
        let ed = out.get(ek).copied().unwrap_or_default();
        let bd = out.get(bk).copied().unwrap_or_default();
        let cd = out.get(ck).copied().unwrap_or_default();

        let e_eye = (ed.size - 1.0).abs() / 0.30
            + ed.move_xyz.x.abs() / 0.005
            + ed.angle.abs() / 12.0
            + (ed.depth - 1.0).abs() / 0.45
            + ed.fold.abs();
        let e_brow = bd.move_xyz.y.abs() / 0.008
            + (bd.depth - 1.0).abs() / 0.45
            + bd.angle.abs() / 15.0;
        let e_cheek = cd.move_xyz.y.abs() / 0.008 + (cd.width - 1.0).abs() / 0.30;

        // Compress stacked eye sub-fields so eye rim stays smoothly oval.
        let mut g_eye = if e_eye > 1.05 {
            (1.05 / (1.05 + 0.85 * (e_eye - 1.05))).clamp(0.38, 1.0)
        } else {
            1.0
        };
        let mut g_brow = if e_brow > 1.10 {
            (1.10 / (1.10 + 0.75 * (e_brow - 1.10))).clamp(0.42, 1.0)
        } else {
            1.0
        };
        let mut g_cheek = 1.0;

        let e_total = e_eye + e_brow + e_cheek;
        if e_total > 1.65 {
            let g_zone = (1.65 / (1.65 + 0.55 * (e_total - 1.65))).clamp(0.48, 1.0);
            g_eye *= g_zone;
            g_brow *= g_zone;
            g_cheek *= g_zone;
        }
        // Opposing vertical eye squeeze (low brow + large eye or raised cheek).
        if bd.move_xyz.y < -0.002 && (ed.size > 1.04 || cd.move_xyz.y > 0.002) {
            g_brow *= 0.72;
            g_cheek *= 0.78;
        }
        // Outer-canthus crease guard (strong tilt/depth colliding with raised/wide cheekbone).
        let canthus_squeeze =
            (ed.angle.abs() > 4.0 || (ed.depth - 1.0).abs() > 0.12) && (cd.move_xyz.y > 0.002 || cd.width > 1.08);
        if canthus_squeeze {
            g_cheek *= 0.78;
        }
        // Brow-forehead crease guard (high/protruding/angled brow meeting shortened forehead).
        if (bd.move_xyz.y > 0.002 || bd.depth > 1.10) && (fh_len < 0.95 || bd.angle.abs() > 4.0) {
            g_brow *= 0.70;
        }

        if let Some(d) = out.get_mut(ek) {
            damp_dial(d, g_eye);
            if canthus_squeeze {
                d.angle *= 0.72;
            }
            // Prevent large-eye + strong negative fold from over-retracting upper lid at outer corner.
            if ed.size > 1.12 && ed.fold < -0.35 {
                d.fold *= 0.65;
            }
        }
        if let Some(d) = out.get_mut(bk) {
            damp_dial(d, g_brow);
        }
        if let Some(d) = out.get_mut(ck) {
            damp_dial(d, g_cheek);
        }
    }

    // 2. Nose sub-dial collision zone (`nose`, `nose_bridge`, `nose_tip`, `nostrils`).
    {
        let nd = out.get("nose").copied().unwrap_or_default();
        let nbd = out.get("nose_bridge").copied().unwrap_or_default();
        let ntd = out.get("nose_tip").copied().unwrap_or_default();
        let nsl = out.get("nostril_l").copied().unwrap_or_default();
        let nsr = out.get("nostril_r").copied().unwrap_or_default();

        let e_nose = (nd.width - 1.0).abs() / 0.30
            + (nd.length - 1.0).abs() / 0.25
            + (nbd.depth - 1.0).abs() / 0.45
            + nbd.curve.abs()
            + ntd.move_xyz.y.abs() / 0.008
            + (ntd.size - 1.0).abs() / 0.40
            + 0.5 * ((nsl.width - 1.0).abs() + (nsr.width - 1.0).abs()) / 0.35
            + 0.5 * (nsl.flare.abs() + nsr.flare.abs());
        if e_nose > 1.50 {
            let g_n = (1.50 / (1.50 + 0.70 * (e_nose - 1.50))).clamp(0.42, 1.0);
            for k in ["nose_bridge", "nose_tip", "nostril_l", "nostril_r"] {
                if let Some(d) = out.get_mut(k) {
                    damp_dial(d, g_n);
                }
            }
            if let Some(d) = out.get_mut("nose") {
                d.width = 1.0 + (d.width - 1.0) * (0.35 + 0.65 * g_n);
                d.length = 1.0 + (d.length - 1.0) * (0.35 + 0.65 * g_n);
            }
        }
        // Damp opposing bridge-curve vs tip-pitch S-twist, and smooth stacked high-depth +
        // convex-curve dorsal humps so the nasion/glabella transition never steps sharply.
        if nbd.curve * ntd.move_xyz.y > 0.0005 {
            if let Some(d) = out.get_mut("nose_bridge") {
                d.curve *= 0.55;
            }
            if let Some(d) = out.get_mut("nose_tip") {
                d.move_xyz.y *= 0.55;
            }
        }
        if nbd.depth > 1.10 && nbd.curve > 0.35 {
            if let Some(d) = out.get_mut("nose_bridge") {
                d.curve *= 0.65;
                d.depth = 1.0 + (d.depth - 1.0) * 0.78;
            }
        }
        // Prevent stacked nostril collapse when narrow nose meets narrow/unflared nostrils.
        if nd.width < 0.95 {
            for k in ["nostril_l", "nostril_r"] {
                if let Some(d) = out.get_mut(k) {
                    if d.width < 1.0 {
                        d.width = 1.0 + (d.width - 1.0) * 0.55;
                    }
                    if d.flare < 0.0 {
                        d.flare *= 0.55;
                    }
                }
            }
        }
    }

    // 3. Mouth / Lip / Corner / Chin collision zone.
    {
        let md = out.get("mouth").copied().unwrap_or_default();
        let lu = out.get("lip_upper").copied().unwrap_or_default();
        let ll = out.get("lip_lower").copied().unwrap_or_default();
        let mcl = out.get("mouth_corner_l").copied().unwrap_or_default();
        let mcr = out.get("mouth_corner_r").copied().unwrap_or_default();

        let e_mouth = (md.width - 1.0).abs() / 0.25
            + md.move_xyz.y.abs() / 0.008
            + 0.5 * ((lu.fullness - 1.0).abs() + (ll.fullness - 1.0).abs()) / 0.45
            + 0.5 * ((lu.size - 1.0).abs() + (ll.size - 1.0).abs()) / 0.40
            + 0.5 * (mcl.move_xyz.y.abs() + mcr.move_xyz.y.abs()) / 0.006;
        if e_mouth > 1.35 {
            let g_m = (1.35 / (1.35 + 0.80 * (e_mouth - 1.35))).clamp(0.42, 1.0);
            for k in ["lip_upper", "lip_lower", "mouth_corner_l", "mouth_corner_r"] {
                if let Some(d) = out.get_mut(k) {
                    damp_dial(d, g_m);
                }
            }
            if let Some(d) = out.get_mut("mouth") {
                let g_mc = 0.35 + 0.65 * g_m;
                let g_w = if d.width < 0.92 { g_mc * 0.78 } else { g_mc };
                d.width = 1.0 + (d.width - 1.0) * g_w;
                d.move_xyz = d.move_xyz.scale(g_mc);
            }
        }
        // Prevent narrow + thick-lip + downturned-corner horseshoe collapse, and thin-lip +
        // upturned-corner zipper creases on F1's closed sculpted mouth.
        let mc_y_avg = 0.5 * (mcl.move_xyz.y + mcr.move_xyz.y);
        let thick_lips = lu.size > 1.04 || ll.size > 1.04 || lu.fullness > 1.06 || ll.fullness > 1.06;
        let thin_lips = lu.size < 0.96 || ll.size < 0.96 || lu.fullness < 0.94 || ll.fullness < 0.94;
        if mc_y_avg < -0.001 && (thick_lips || md.width < 0.96) {
            for k in ["mouth_corner_l", "mouth_corner_r"] {
                if let Some(d) = out.get_mut(k) {
                    d.move_xyz.y *= 0.35;
                }
            }
            for k in ["lip_upper", "lip_lower"] {
                if let Some(d) = out.get_mut(k) {
                    if d.size > 1.0 {
                        d.size = 1.0 + (d.size - 1.0) * 0.72;
                    }
                }
            }
        } else if mc_y_avg > 0.001 && (thin_lips || md.width > 1.05) {
            for k in ["mouth_corner_l", "mouth_corner_r"] {
                if let Some(d) = out.get_mut(k) {
                    d.move_xyz.y *= 0.50;
                }
            }
        }

        let ch_dep = out.get("chin").map(|d| d.depth).unwrap_or(1.0);
        let chin_recede = (1.0 - ch_dep).clamp(0.0, 0.5) / 0.35;
        let chin_damp = (1.0 - 0.50 * chin_recede).clamp(0.45, 1.0);
        for k in ["lip_upper", "lip_lower"] {
            if let Some(d) = out.get_mut(k) {
                let push = (d.fullness - 1.0).max(0.0) + 0.75 * (d.size - 1.0).max(0.0);
                let stack_g = if push > 0.35 {
                    (0.35 / (0.35 + 0.90 * (push - 0.35))).clamp(0.40, 1.0)
                } else {
                    1.0
                };
                let g_fwd = stack_g * chin_damp;
                if d.fullness > 1.0 {
                    d.fullness = 1.0 + (d.fullness - 1.0) * g_fwd;
                }
                if d.size > 1.0 {
                    d.size = 1.0 + (d.size - 1.0) * g_fwd;
                }
            }
        }
    }

    // 4. Skull / Forehead / Chin / Jaw proportion collision zone: prevent aligned vertical
    //    elongation/compression (`head.size + head.length + forehead.length + chin.length - head.width`)
    //    from turning extreme mixes into coneheads or pancakes while leaving normal mixes untouched.
    {
        let hd = out.get("head").copied().unwrap_or_default();
        let fh_l = out.get("forehead").map(|d| d.length).unwrap_or(1.0);
        let ch_l = out.get("chin").map(|d| d.length).unwrap_or(1.0);
        let jw_w = out.get("jaw").map(|d| d.width).unwrap_or(1.0);

        let n_v_terms = usize::from((hd.size - 1.0).abs() > 1e-4)
            + usize::from((hd.length - 1.0).abs() > 1e-4)
            + usize::from((hd.width - 1.0).abs() > 1e-4)
            + usize::from((fh_l - 1.0).abs() > 1e-4)
            + usize::from((ch_l - 1.0).abs() > 1e-4);
        let v_stretch = (hd.size - 1.0)
            + (hd.length - 1.0)
            + 0.45 * (fh_l - 1.0)
            + 0.45 * (ch_l - 1.0)
            - 0.65 * (hd.width - 1.0);
        if n_v_terms >= 2 && v_stretch.abs() > 0.24 {
            let g_v = (0.24 / (0.24 + 1.15 * (v_stretch.abs() - 0.24))).clamp(0.36, 1.0);
            if let Some(d) = out.get_mut("head") {
                d.size = 1.0 + (d.size - 1.0) * g_v;
                d.length = 1.0 + (d.length - 1.0) * g_v;
                d.width = 1.0 + (d.width - 1.0) * g_v;
            }
            if let Some(d) = out.get_mut("forehead") {
                d.length = 1.0 + (d.length - 1.0) * g_v;
            }
            if let Some(d) = out.get_mut("chin") {
                d.length = 1.0 + (d.length - 1.0) * g_v;
            }
        }
        // Prevent same-direction `head.length` + `forehead.length` from over-elongating or
        // flattening the bare cranial dome above the brows.
        if (hd.length > 1.04 && fh_l > 1.04) || (hd.length < 0.96 && fh_l < 0.96) {
            let g_dome = if hd.length > 1.04 { 0.62 } else { 0.72 };
            if let Some(d) = out.get_mut("forehead") {
                d.length = 1.0 + (d.length - 1.0) * g_dome;
            }
        }
        let hd_w_now = out.get("head").map(|d| d.width).unwrap_or(1.0);
        let w_stack = (hd_w_now - 1.0) + 0.65 * (jw_w - 1.0);
        if w_stack.abs() > 0.22 {
            let g_w = (0.22 / (0.22 + 0.80 * (w_stack.abs() - 0.22))).clamp(0.55, 1.0);
            if let Some(d) = out.get_mut("jaw") {
                d.width = 1.0 + (d.width - 1.0) * g_w;
            }
        }
    }

    // 5. Ear / Lobe / Tip / Skull-height collision zone: prevent large `ears.size` + tall skull +
    //    `ear_lobes.size` + `ear_tips.point` from stacking into oversized flat vertical fins.
    {
        let hd = out.get("head").copied().unwrap_or_default();
        let skull_h_boost = ((hd.size - 1.0) + (hd.length - 1.0)).abs() / 0.25;
        for (ek, lk, tk) in [
            ("ear_l", "ear_lobe_l", "ear_tip_l"),
            ("ear_r", "ear_lobe_r", "ear_tip_r"),
        ] {
            let er = out.get(ek).copied().unwrap_or_default();
            let el = out.get(lk).copied().unwrap_or_default();
            let et = out.get(tk).copied().unwrap_or_default();
            let n_ear_terms = usize::from((er.size - 1.0).abs() > 1e-4)
                + usize::from(er.flare.abs() > 1e-4)
                + usize::from(er.angle.abs() > 1e-4)
                + usize::from((el.size - 1.0).abs() > 1e-4)
                + usize::from(et.point.abs() > 1e-4)
                + usize::from(skull_h_boost > 0.05);
            let e_ear = (er.size - 1.0).abs() / 0.30
                + er.flare.abs()
                + er.angle.abs() / 15.0
                + (el.size - 1.0).abs() / 0.40
                + et.point.abs()
                + 0.75 * skull_h_boost;
            if n_ear_terms >= 2 && e_ear > 1.35 {
                let g_e = (1.35 / (1.35 + 0.75 * (e_ear - 1.35))).clamp(0.45, 1.0);
                for k in [ek, lk, tk] {
                    if let Some(d) = out.get_mut(k) {
                        damp_dial(d, g_e);
                    }
                }
            }
            if let Some(d) = out.get_mut(ek) {
                if d.flare < -0.25 && d.size > 1.05 {
                    d.flare *= 0.60;
                }
            }
        }
    }

    out
}

/// Extract ordered closed 2D/3D eye-opening rim contours `[left_loop, right_loop]` from the
/// recessed eye-socket pockets on `sv_ref`, oriented CCW in the front plane `(ex, ey)`.
fn extract_eye_opening_loops(ctx: &FaceCtx, sv_ref: &[Vec3]) -> [Vec<usize>; 2] {
    let hs = ctx.hs;
    let mut out = [Vec::new(), Vec::new()];
    for (si, (eink, eoutk, ulk, llk)) in [
        ("eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l"),
        ("eye_inner_r", "eye_outer_r", "eye_upper_lid_r", "eye_lower_lid_r"),
    ]
    .into_iter()
    .enumerate()
    {
        let ein = ctx.lm(eink);
        let eout = ctx.lm(eoutk);
        let ul = ctx.lm(ulk);
        let ll = ctx.lm(llk);
        let ec = Vec3::new(0.5 * (ein.x + eout.x), 0.5 * (ul.y + ll.y), 0.5 * (ein.z + eout.z));
        let rx = (0.5 * (eout.x - ein.x).abs()).max(0.011 * hs);
        let ry = (0.5 * (ul.y - ll.y).abs()).max(0.005 * hs);

        let mut cand: Vec<(usize, f64)> = Vec::new();
        for &i in &ctx.head_verts {
            let q = ctx.to_local(sv_ref[i]);
            let dx = (q.x - ec.x) / (1.35 * rx);
            let dy = (q.y - ec.y) / (1.55 * ry);
            if dx * dx + dy * dy <= 1.0 && q.z > ec.z - 0.04 * hs {
                cand.push((i, q.z));
            }
        }
        if cand.len() < 8 {
            continue;
        }
        let z_min = cand.iter().map(|&(_, z)| z).fold(f64::INFINITY, f64::min);
        let z_rim = ul.z.min(ll.z);
        let z_cut = 0.5 * (z_min + z_rim);
        let pocket: HashSet<usize> = cand.iter().filter(|&&(_, z)| z < z_cut).map(|&(i, _)| i).collect();

        let mut edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
        for f in &ctx.head_faces {
            let in_p = f.iter().filter(|&&vi| pocket.contains(&vi)).count();
            if in_p >= 3 {
                let m = f.len();
                for k in 0..m {
                    *edge_cnt.entry(canon_edge(f[k], f[(k + 1) % m])).or_insert(0) += 1;
                }
            }
        }
        let mut adj_b: HashMap<usize, Vec<usize>> = HashMap::new();
        for (&(a, b), &c) in &edge_cnt {
            if c == 1 {
                adj_b.entry(a).or_default().push(b);
                adj_b.entry(b).or_default().push(a);
            }
        }
        for nbs in adj_b.values_mut() {
            nbs.sort_unstable();
        }

        // Walk longest simple closed cycle on the pocket boundary.
        let mut best_cycle: Vec<usize> = Vec::new();
        let mut used: HashSet<usize> = HashSet::new();
        let mut starts: Vec<usize> = adj_b.keys().copied().collect();
        starts.sort_unstable();
        for start in starts {
            if used.contains(&start) {
                continue;
            }
            let mut cyc = vec![start];
            used.insert(start);
            let mut prev = start;
            let mut cur = match adj_b.get(&start).and_then(|v| v.first()) {
                Some(&nx) => nx,
                None => continue,
            };
            let mut closed = false;
            for _ in 0..256 {
                if cur == start {
                    closed = true;
                    break;
                }
                if used.contains(&cur) {
                    break;
                }
                cyc.push(cur);
                used.insert(cur);
                let Some(nbs) = adj_b.get(&cur) else { break };
                let next_opt = nbs
                    .iter()
                    .copied()
                    .find(|&nb| nb != prev && (nb == start || !used.contains(&nb)));
                let Some(nx) = next_opt else { break };
                prev = cur;
                cur = nx;
            }
            if closed && cyc.len() > best_cycle.len() {
                best_cycle = cyc;
            }
        }

        if best_cycle.len() >= 6 {
            // Ensure CCW orientation in front plane `(ex, ey)`.
            let m = best_cycle.len();
            let mut area2 = 0.0_f64;
            for k in 0..m {
                let p0 = ctx.to_local(sv_ref[best_cycle[k]]);
                let p1 = ctx.to_local(sv_ref[best_cycle[(k + 1) % m]]);
                area2 += p0.x * p1.y - p1.x * p0.y;
            }
            if area2 < 0.0 {
                best_cycle.reverse();
            }
            out[si] = best_cycle;
        }
    }
    out
}

/// Signed 2D turning angles (degrees) at every vertex of a CCW closed contour projected onto `(ex, ey)`.
/// Positive = convex, negative = reflex corner.
fn contour_turning_angles_deg(ctx: &FaceCtx, sv: &[Vec3], loop_v: &[usize]) -> Vec<f64> {
    let m = loop_v.len();
    if m < 3 {
        return Vec::new();
    }
    let pts: Vec<(f64, f64)> = loop_v
        .iter()
        .map(|&v| {
            let q = ctx.to_local(sv[v]);
            (q.x, q.y)
        })
        .collect();
    let mut out = Vec::with_capacity(m);
    for k in 0..m {
        let p_prev = pts[(k + m - 1) % m];
        let p_cur = pts[k];
        let p_next = pts[(k + 1) % m];
        let ax = p_cur.0 - p_prev.0;
        let ay = p_cur.1 - p_prev.1;
        let bx = p_next.0 - p_cur.0;
        let by = p_next.1 - p_cur.1;
        let la = (ax * ax + ay * ay).sqrt();
        let lb = (bx * bx + by * by).sqrt();
        if la <= 1e-12 || lb <= 1e-12 {
            out.push(0.0);
        } else {
            let cr = (ax * by - ay * bx) / (la * lb);
            let dt = (ax * bx + ay * by) / (la * lb);
            out.push(cr.atan2(dt).to_degrees());
        }
    }
    out
}

/// Enforce the lip profile E-line (`lip_upper` and `lip_lower` stay behind `nose_tip -> chin`).
fn enforce_lip_eline_guard(ctx_base: &FaceCtx, sv_base: &[Vec3], sv: &mut [Vec3]) {
    let hs = ctx_base.hs;
    let (Some(&nt_i), Some(&ch_i)) = (ctx_base.lm_vert.get("nose_tip"), ctx_base.lm_vert.get("chin"))
    else {
        return;
    };
    let nt_w = sv[nt_i];
    let ch_w = sv[ch_i];
    let dy_e = (nt_w.y - ch_w.y).max(0.02);
    let z_eline = |y: f64| -> f64 {
        let t = ((y - ch_w.y) / dy_e).clamp(-0.1, 1.1);
        ch_w.z + t * (nt_w.z - ch_w.z)
    };
    let margin = 0.0018 * hs;

    let lu_l = ctx_base.lm("lip_upper");
    let ll_l = ctx_base.lm("lip_lower");
    let mcl_l = ctx_base.lm("mouth_corner_l");
    let mcr_l = ctx_base.lm("mouth_corner_r");
    let nt_l = ctx_base.lm("nose_tip");
    let ch_l = ctx_base.lm("chin");
    let mc_hw = (0.5 * (mcl_l.x.abs() + mcr_l.x.abs())).max(0.018 * hs);
    let lip_cy = 0.5 * (lu_l.y + ll_l.y);
    let y_lo = ch_l.y + 0.004 * hs;
    let y_hi = nt_l.y - 0.004 * hs;
    let z_back = (mcl_l.z.min(mcr_l.z) - 0.026 * hs).min(lu_l.z.min(ll_l.z) - 0.028 * hs);

    let lip_y_lo = (ll_l.y - 0.005 * hs).max(ch_l.y + 0.008 * hs);
    let lip_y_hi = (lu_l.y + 0.004 * hs).min(nt_l.y - 0.010 * hs);
    let mut max_ov = 0.0_f64;
    for k in ["lip_upper", "lip_lower"] {
        if let Some(&li) = ctx_base.lm_vert.get(k) {
            let ov = sv[li].z - (z_eline(sv[li].y) - margin);
            if ov > max_ov {
                max_ov = ov;
            }
        }
    }
    for &i in &ctx_base.head_verts {
        let q = ctx_base.to_local(sv_base[i]);
        if q.x.abs() <= mc_hw + 0.004 * hs && q.y >= lip_y_lo && q.y <= lip_y_hi && q.z > z_back {
            let ov = sv[i].z - (z_eline(sv[i].y) - margin);
            if ov > max_ov {
                max_ov = ov;
            }
        }
    }
    if max_ov > 1e-5 {
        let rx = mc_hw + 0.026 * hs;
        let ry_up = (y_hi - lip_cy).max(0.012 * hs);
        let ry_dn = (lip_cy - y_lo).max(0.012 * hs);
        for &i in &ctx_base.head_verts {
            let q = ctx_base.to_local(sv_base[i]);
            if q.x.abs() >= rx || q.y <= y_lo || q.y >= y_hi || q.z <= z_back {
                continue;
            }
            let wx = plateau_smooth(q.x.abs() / rx, 0.55);
            let wy = if q.y >= lip_cy {
                plateau_smooth((q.y - lip_cy) / ry_up, 0.45)
            } else {
                plateau_smooth((lip_cy - q.y) / ry_dn, 0.45)
            };
            let wz = smoothstep01((q.z - z_back) / (0.018 * hs));
            let excl = exclude_point(q, nt_l, 0.003 * hs, 0.010 * hs)
                * exclude_point(q, ch_l, 0.003 * hs, 0.010 * hs);
            let w = wx * wy * wz * excl;
            if w > 1e-5 {
                sv[i].z -= max_ov * w;
            }
        }
    }
    for k in ["lip_upper", "lip_lower"] {
        if let Some(&li) = ctx_base.lm_vert.get(k) {
            let z_cap = z_eline(sv[li].y) - margin;
            if sv[li].z > z_cap {
                let excess = sv[li].z - z_cap;
                let lp = sv[li];
                for &i in &ctx_base.head_verts {
                    let d = sv[i].sub(lp).length();
                    if d < 0.032 * hs {
                        let q = ctx_base.to_local(sv_base[i]);
                        let excl = exclude_point(q, nt_l, 0.002 * hs, 0.008 * hs)
                            * exclude_point(q, ch_l, 0.002 * hs, 0.008 * hs);
                        let w = plateau_smooth(d / (0.032 * hs), 0.28) * excl;
                        if w > 1e-5 {
                            sv[i].z -= excess * w;
                        }
                    }
                }
            }
        }
    }
}

/// Layer 2 of the Mix Look Guard: enforces all 4 geometric look rules on multi-dial mixes
/// against the raw base face (`ctx_base`, `sv_base`) using purely rotation-, scale-, and
/// translation-invariant operators:
/// 1) diffused fine-dial damping toward `sv_pre`,
/// 2) diffused 2D contour straightening for eye-opening reflex corners,
/// 3) smooth Gaussian clearance for nostrils and lip profile E-line, and
/// 4) targeted umbrella Laplacian smoothing on any remaining dihedral crease sharper than base.
fn apply_face_mix_look_guard(
    ctx_base: &FaceCtx,
    sv_base: &[Vec3],
    sv_pre: &[Vec3],
    sv: &mut [Vec3],
) {
    let hs = ctx_base.hs;
    let n = sv.len();

    let relax_eye_loops = |eye_loops: &[Vec<usize>; 2], sv: &mut [Vec3], max_iters: usize| -> bool {
        let mut moved_any = false;
        let mut field_w = vec![0.0_f64; n];
        let mut next_w = vec![0.0_f64; n];
        let mut field_vec = vec![Vec3::ZERO; n];
        let mut next_vec = vec![Vec3::ZERO; n];
        let mut mark = vec![false; n];
        let mut is_seed = vec![false; n];
        let mut nodes: Vec<usize> = Vec::new();
        let mut is_loop = vec![false; n];
        for loop_v in eye_loops {
            if loop_v.len() < 6 {
                continue;
            }
            for &vi in loop_v {
                is_loop[vi] = true;
            }
            let base_ang = contour_turning_angles_deg(ctx_base, sv_base, loop_v);
            let base_min_reflex = base_ang.iter().copied().fold(0.0_f64, f64::min);
            let m = loop_v.len();
            for iter in 0..max_iters {
                let cur_ang = contour_turning_angles_deg(ctx_base, sv, loop_v);
                let mut any_bad = false;
                for k in 0..m {
                    if cur_ang[k] < base_min_reflex - 0.55 {
                        any_bad = true;
                        let vi = loop_v[k];
                        let vp = loop_v[(k + m - 1) % m];
                        let vn = loop_v[(k + 1) % m];
                        let mid = sv[vp].add(sv[vn]).scale(0.5);
                        let delta = mid.sub(sv[vi]);
                        // Project shift into front `(ex, ey)` plane (plus gentle Z average) so
                        // reflex corners straighten cleanly without pulling the socket forward.
                        let d_xy = ctx_base
                            .ex
                            .scale(delta.dot(ctx_base.ex))
                            .add(ctx_base.ey.scale(delta.dot(ctx_base.ey)))
                            .add(ctx_base.ez.scale(0.35 * delta.dot(ctx_base.ez)));
                        if !mark[vi] {
                            mark[vi] = true;
                            is_seed[vi] = true;
                            field_w[vi] = 1.0;
                            field_vec[vi] = d_xy.scale(0.40);
                            nodes.push(vi);
                        } else {
                            field_vec[vi] = field_vec[vi].add(d_xy.scale(0.40));
                        }
                    }
                }
                if !any_bad {
                    break;
                }
                moved_any = true;
                for _ in 0..2 {
                    let cur_len = nodes.len();
                    for idx in 0..cur_len {
                        let u = nodes[idx];
                        for &nb in &ctx_base.adj_head[u] {
                            if !mark[nb] && !is_loop[nb] && sv_base[nb].y >= ctx_base.neck_cut_y {
                                mark[nb] = true;
                                nodes.push(nb);
                            }
                        }
                    }
                    for &u in &nodes {
                        if is_seed[u] {
                            next_w[u] = 1.0;
                            next_vec[u] = field_vec[u];
                            continue;
                        }
                        let nbs = &ctx_base.adj_head[u];
                        if nbs.is_empty() {
                            next_w[u] = 0.0;
                            next_vec[u] = Vec3::ZERO;
                        } else {
                            let inv = 1.0 / (nbs.len() as f64);
                            let mut sw = 0.0;
                            let mut sv_acc = Vec3::ZERO;
                            for &nb in nbs {
                                sw += field_w[nb];
                                sv_acc = sv_acc.add(field_vec[nb]);
                            }
                            next_w[u] = 0.35 * field_w[u] + 0.65 * sw * inv;
                            next_vec[u] = field_vec[u].scale(0.35).add(sv_acc.scale(0.65 * inv));
                        }
                    }
                    for &u in &nodes {
                        field_w[u] = next_w[u];
                        field_vec[u] = next_vec[u];
                        next_w[u] = 0.0;
                        next_vec[u] = Vec3::ZERO;
                    }
                }
                for &u in &nodes {
                    let w = field_w[u];
                    if w > 1e-4 {
                        let p_base_u = if iter < 8 {
                            let dv_fine = sv[u].sub(sv_pre[u]);
                            sv_pre[u].add(dv_fine.scale(1.0 - 0.12 * w))
                        } else {
                            sv[u]
                        };
                        let cand = p_base_u.add(field_vec[u]);
                        let too_close = ctx_base.adj_head[u]
                            .iter()
                            .any(|&nb| cand.sub(sv[nb]).length_sq() < 4e-9);
                        if !too_close {
                            sv[u] = cand;
                        }
                    }
                    field_w[u] = 0.0;
                    field_vec[u] = Vec3::ZERO;
                    mark[u] = false;
                    is_seed[u] = false;
                }
                nodes.clear();
            }
            for &vi in loop_v {
                is_loop[vi] = false;
            }
        }
        moved_any
    };

    let enforce_nostrils = |sv: &mut [Vec3]| {
        if let (Some(&nt_i), Some(&nsl_i), Some(&nsr_i)) = (
            ctx_base.lm_vert.get("nose_tip"),
            ctx_base.lm_vert.get("nostril_l"),
            ctx_base.lm_vert.get("nostril_r"),
        ) {
            let base_gl = (sv_base[nsl_i].x - sv_base[nt_i].x).max(0.003 * hs);
            let base_gr = (sv_base[nt_i].x - sv_base[nsr_i].x).max(0.003 * hs);
            let base_sp = (sv_base[nsl_i].x - sv_base[nsr_i].x).max(0.006 * hs);
            for iter in 0..20 {
                let gl = sv[nsl_i].x - sv[nt_i].x;
                let gr = sv[nt_i].x - sv[nsr_i].x;
                let sp = sv[nsl_i].x - sv[nsr_i].x;
                let bad_l = gl < 0.68 * base_gl;
                let bad_r = gr < 0.68 * base_gr;
                let bad_sp = sp < 0.68 * base_sp;
                if !bad_l && !bad_r && !bad_sp {
                    break;
                }
                for (sgn, bad, center_i, deficit) in [
                    (1.0_f64, bad_l || bad_sp, nsl_i, (0.70 * base_gl - gl).max(0.5 * (0.70 * base_sp - sp)).max(0.0)),
                    (-1.0_f64, bad_r || bad_sp, nsr_i, (0.70 * base_gr - gr).max(0.5 * (0.70 * base_sp - sp)).max(0.0)),
                ] {
                    if !bad {
                        continue;
                    }
                    let cp = sv_pre[center_i];
                    for &i in &ctx_base.head_verts {
                        let d = sv_pre[i].sub(cp).length();
                        if d < 0.022 * hs {
                            let w = plateau_smooth(d / (0.022 * hs), 0.30);
                            if iter < 8 {
                                let dv = sv[i].sub(sv_pre[i]);
                                sv[i] = sv_pre[i].add(dv.scale(1.0 - 0.28 * w));
                            } else if deficit > 1e-6 && sgn * sv[i].x > 0.0015 * hs {
                                sv[i].x += sgn * deficit * 0.45 * w;
                            }
                        }
                    }
                }
            }
        }
    };

    // --- Guard 1: Eye Opening Contour Smoothness Guard (no reflex corners beyond base) ---
    let eye_loops = extract_eye_opening_loops(ctx_base, sv_base);
    relax_eye_loops(&eye_loops, sv, 48);

    // --- Guard 2: Nostril Open Guard ---
    enforce_nostrils(sv);

    // --- Guard 3: Lip Profile E-Line (`nose_tip -> chin`) ---
    enforce_lip_eline_guard(ctx_base, sv_base, sv);

    // --- Guard 4: Local Dihedral Angle Crease Guard (no crease sharper than base at that spot) ---
    let nf = ctx_base.head_faces.len();
    let mut face_edge_map: HashMap<(usize, usize), (usize, usize, u8)> = HashMap::with_capacity(nf * 2);
    for (fi, f) in ctx_base.head_faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            let e = canon_edge(f[k], f[(k + 1) % m]);
            face_edge_map
                .entry(e)
                .and_modify(|slot| {
                    if slot.2 == 1 {
                        slot.1 = fi;
                    }
                    slot.2 = slot.2.saturating_add(1);
                })
                .or_insert((fi, 0, 1));
        }
    }
    let mut vert_min_d = vec![1.0_f64; n];
    let mut raw_pairs: Vec<(usize, usize, f64)> = Vec::with_capacity(nf * 2);
    for (&(a, b), &(f0, f1, cnt)) in &face_edge_map {
        if cnt != 2 {
            continue;
        }
        if ctx_base.base_face_norms[f0].length_sq() <= 0.5
            || ctx_base.base_face_norms[f1].length_sq() <= 0.5
        {
            continue;
        }
        let d_base = ctx_base.base_face_norms[f0]
            .dot(ctx_base.base_face_norms[f1])
            .clamp(-1.0, 1.0);
        if d_base < vert_min_d[a] {
            vert_min_d[a] = d_base;
        }
        if d_base < vert_min_d[b] {
            vert_min_d[b] = d_base;
        }
        raw_pairs.push((f0, f1, d_base));
    }
    let mut spot_min_d = vert_min_d.clone();
    for &i in &ctx_base.head_verts {
        let mut md = vert_min_d[i];
        for &nb in &ctx_base.adj_head[i] {
            if vert_min_d[nb] < md {
                md = vert_min_d[nb];
            }
        }
        spot_min_d[i] = md;
    }
    let mut active_pairs: Vec<(usize, usize, f64)> = Vec::with_capacity(raw_pairs.len());
    for (f0, f1, d_base) in raw_pairs {
        // Restrict face-crease guard to faces strictly above the neck seam (`neck_cut_y`).
        if !ctx_base.head_faces[f0]
            .iter()
            .chain(ctx_base.head_faces[f1].iter())
            .all(|&v| sv_base[v].y >= ctx_base.neck_cut_y)
        {
            continue;
        }
        let mut d_allow = d_base;
        for &v in ctx_base.head_faces[f0].iter().chain(ctx_base.head_faces[f1].iter()) {
            if spot_min_d[v] < d_allow {
                d_allow = spot_min_d[v];
            }
        }
        let trig_deg = (d_allow.acos().to_degrees() + 0.70).min(179.9);
        let mut d_trig = trig_deg.to_radians().cos();
        if d_base >= -0.20 {
            d_trig = d_trig.max(-0.18);
        }
        active_pairs.push((f0, f1, d_trig));
    }

    // Map vertex -> incident head_faces for fast incremental normal updates (no full-mesh recompute).
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (fi, f) in ctx_base.head_faces.iter().enumerate() {
        for &v in f {
            vert_faces[v].push(fi);
        }
    }

    let mut cur_norms = vec![Vec3::ZERO; nf];
    for fi in 0..nf {
        cur_norms[fi] = poly_face_normal(sv, &ctx_base.head_faces[fi]);
    }
    // Lazy isotropic base-fit `(c_base, c_pre, s_iso)` used ONLY on rare stubborn creases
    // (`iter >= 95`), where pure dihedral-plane opening stalls between opposing bends.
    let mut iso_cache: Option<(Vec3, Vec3, f64)> = None;
    let mut shift_acc = vec![Vec3::ZERO; n];
    let mut shift_cnt = vec![0u32; n];
    let mut field_w = vec![0.0_f64; n];
    let mut next_w = vec![0.0_f64; n];
    let mut mark = vec![false; n];
    let mut is_seed = vec![false; n];
    let mut dirty_face = vec![false; nf];
    let mut dirty_faces: Vec<usize> = Vec::new();
    let mut nodes: Vec<usize> = Vec::new();
    let mut touched: Vec<usize> = Vec::new();

    let run_crease_relax = |sv: &mut [Vec3],
                            cur_norms: &mut [Vec3],
                            iso_cache: &mut Option<(Vec3, Vec3, f64)>,
                            shift_acc: &mut [Vec3],
                            shift_cnt: &mut [u32],
                            field_w: &mut [f64],
                            next_w: &mut [f64],
                            mark: &mut [bool],
                            is_seed: &mut [bool],
                            dirty_face: &mut [bool],
                            dirty_faces: &mut Vec<usize>,
                            nodes: &mut Vec<usize>,
                            touched: &mut Vec<usize>,
                            max_iters: usize,
                            allow_fine_retract: bool|
     -> usize {
        let mut ran = 0usize;
        for iter in 0..max_iters {
            for &fi in dirty_faces.iter() {
                cur_norms[fi] = poly_face_normal(sv, &ctx_base.head_faces[fi]);
                dirty_face[fi] = false;
            }
            dirty_faces.clear();
            touched.clear();
            nodes.clear();

            let do_fine = allow_fine_retract && iter < 6;
            let do_iso = iter >= 95;
            for &(f0, f1, d_trig) in &active_pairs {
                let n0 = cur_norms[f0];
                let n1 = cur_norms[f1];
                let d_cur = n0.dot(n1).clamp(-1.0, 1.0);
                if d_cur >= d_trig {
                    continue;
                }
                // Deduplicate vertices of `f0 U f1` (at most 8 for quads).
                let mut uniq = [0usize; 8];
                let mut ulen = 0usize;
                for &v in ctx_base.head_faces[f0].iter().chain(ctx_base.head_faces[f1].iter()) {
                    if !uniq[..ulen].contains(&v) && ulen < 8 {
                        uniq[ulen] = v;
                        ulen += 1;
                    }
                    if (do_fine || do_iso) && sv_base[v].y >= ctx_base.neck_cut_y && !mark[v] {
                        mark[v] = true;
                        is_seed[v] = true;
                        field_w[v] = 1.0;
                        nodes.push(v);
                    }
                }
                if ulen < 3 {
                    continue;
                }
                let s = n0.add(n1);
                let sl = s.length();
                if sl > 0.25 {
                    // Exact zero-drift dihedral-plane opening: push each vertex of `f0 U f1`
                    // strictly along `n_avg` toward the pair's mean plane `(c_pair, n_avg)`.
                    // Sum of shifts is 0.0 (zero volume loss, zero thin-shell collapse).
                    let n_avg = s.scale(1.0 / sl);
                    let mut c_pair = Vec3::ZERO;
                    for &v in &uniq[..ulen] {
                        c_pair = c_pair.add(sv[v]);
                    }
                    c_pair = c_pair.scale(1.0 / (ulen as f64));
                    let k = if iter < 24 { 0.38 } else { 0.46 };
                    for &v in &uniq[..ulen] {
                        if sv_base[v].y < ctx_base.neck_cut_y {
                            continue;
                        }
                        let h = sv[v].sub(c_pair).dot(n_avg);
                        let dp = n_avg.scale(-k * h);
                        if shift_cnt[v] == 0 {
                            touched.push(v);
                        }
                        shift_acc[v] = shift_acc[v].add(dp);
                        shift_cnt[v] += 1;
                    }
                } else {
                    // Near-180-deg total fold fallback: gently pull toward neighbor average.
                    for &v in &uniq[..ulen] {
                        if sv_base[v].y < ctx_base.neck_cut_y || ctx_base.adj_head[v].is_empty() {
                            continue;
                        }
                        let mut avg = Vec3::ZERO;
                        for &nb in &ctx_base.adj_head[v] {
                            avg = avg.add(sv[nb]);
                        }
                        avg = avg.scale(1.0 / (ctx_base.adj_head[v].len() as f64));
                        let dp = avg.sub(sv[v]).scale(0.24);
                        if shift_cnt[v] == 0 {
                            touched.push(v);
                        }
                        shift_acc[v] = shift_acc[v].add(dp);
                        shift_cnt[v] += 1;
                    }
                }
            }
            if touched.is_empty() {
                break;
            }
            ran += 1;

            // Early iterations: softly damp colliding fine-dial displacements 1-ring around creases.
            // Late iterations (`iter >= 95`, rare stubborn edges): gently feather 2 rings toward
            // the isotropic similarity fit of `sv_base` (exact 0.00 deg crease excess, zero shrinkage).
            if (do_fine || do_iso) && !nodes.is_empty() {
                let hops = if do_iso { 2 } else { 1 };
                for _ in 0..hops {
                    let cur_len = nodes.len();
                    for idx in 0..cur_len {
                        let u = nodes[idx];
                        for &nb in &ctx_base.adj_head[u] {
                            if !mark[nb] && sv_base[nb].y >= ctx_base.neck_cut_y {
                                mark[nb] = true;
                                nodes.push(nb);
                            }
                        }
                    }
                    for &u in nodes.iter() {
                        if is_seed[u] {
                            next_w[u] = 1.0;
                        } else {
                            let nbs = &ctx_base.adj_head[u];
                            let avg = if nbs.is_empty() {
                                0.0
                            } else {
                                nbs.iter().map(|&nb| field_w[nb]).sum::<f64>() / (nbs.len() as f64)
                            };
                            next_w[u] = 0.35 * field_w[u] + 0.65 * avg;
                        }
                    }
                    for &u in nodes.iter() {
                        field_w[u] = next_w[u];
                        next_w[u] = 0.0;
                    }
                }
                let iso_params = if do_iso {
                    Some(*iso_cache.get_or_insert_with(|| {
                        let mut cb = Vec3::ZERO;
                        let mut cp = Vec3::ZERO;
                        let mut c = 0usize;
                        for &v in &ctx_base.head_verts {
                            if sv_base[v].y >= ctx_base.neck_cut_y {
                                cb = cb.add(sv_base[v]);
                                cp = cp.add(sv_pre[v]);
                                c += 1;
                            }
                        }
                        if c > 8 {
                            cb = cb.scale(1.0 / (c as f64));
                            cp = cp.scale(1.0 / (c as f64));
                            let mut rb = 0.0;
                            let mut rp = 0.0;
                            for &v in &ctx_base.head_verts {
                                if sv_base[v].y >= ctx_base.neck_cut_y {
                                    rb += sv_base[v].sub(cb).length_sq();
                                    rp += sv_pre[v].sub(cp).length_sq();
                                }
                            }
                            let s = if rb > 1e-10 { (rp / rb).sqrt().clamp(0.75, 1.30) } else { 1.0 };
                            (cb, cp, s)
                        } else {
                            (Vec3::ZERO, Vec3::ZERO, 1.0)
                        }
                    }))
                } else {
                    None
                };
                for &u in nodes.iter() {
                    let w = field_w[u];
                    if w > 1e-4 {
                        if let Some((cb, cp, s_iso)) = iso_params {
                            let p_iso = cp.add(sv_base[u].sub(cb).scale(s_iso));
                            sv[u] = sv[u].scale(1.0 - 0.18 * w).add(p_iso.scale(0.18 * w));
                        } else {
                            let dv_fine = sv[u].sub(sv_pre[u]);
                            sv[u] = sv_pre[u].add(dv_fine.scale(1.0 - 0.14 * w));
                        }
                        for &fi in &vert_faces[u] {
                            if !dirty_face[fi] {
                                dirty_face[fi] = true;
                                dirty_faces.push(fi);
                            }
                        }
                    }
                    field_w[u] = 0.0;
                    mark[u] = false;
                    is_seed[u] = false;
                }
                nodes.clear();
            }

            // Apply averaged zero-drift dihedral-plane opening shifts with edge-collapse guard.
            let max_step = 0.0010 * hs;
            for &v in touched.iter() {
                let dp = shift_acc[v].scale(1.0 / (shift_cnt[v] as f64));
                let l = dp.length();
                let dp_cap = if l > max_step { dp.scale(max_step / l) } else { dp };
                let cand = sv[v].add(dp_cap);
                let too_close = ctx_base.adj_head[v]
                    .iter()
                    .any(|&nb| cand.sub(sv[nb]).length_sq() < 1.0e-9);
                if !too_close {
                    sv[v] = cand;
                    for &fi in &vert_faces[v] {
                        if !dirty_face[fi] {
                            dirty_face[fi] = true;
                            dirty_faces.push(fi);
                        }
                    }
                }
                shift_acc[v] = Vec3::ZERO;
                shift_cnt[v] = 0;
            }
        }
        ran
    };

    let compute_iso_params = |iso_cache: &mut Option<(Vec3, Vec3, f64)>| -> (Vec3, Vec3, f64) {
        *iso_cache.get_or_insert_with(|| {
            let mut cb = Vec3::ZERO;
            let mut cp = Vec3::ZERO;
            let mut c = 0usize;
            for &v in &ctx_base.head_verts {
                if sv_base[v].y >= ctx_base.neck_cut_y {
                    cb = cb.add(sv_base[v]);
                    cp = cp.add(sv_pre[v]);
                    c += 1;
                }
            }
            if c > 8 {
                cb = cb.scale(1.0 / (c as f64));
                cp = cp.scale(1.0 / (c as f64));
                let mut rb = 0.0;
                let mut rp = 0.0;
                for &v in &ctx_base.head_verts {
                    if sv_base[v].y >= ctx_base.neck_cut_y {
                        rb += sv_base[v].sub(cb).length_sq();
                        rp += sv_pre[v].sub(cp).length_sq();
                    }
                }
                let s = if rb > 1e-10 {
                    (rp / rb).sqrt().clamp(0.75, 1.30)
                } else {
                    1.0
                };
                (cb, cp, s)
            } else {
                (Vec3::ZERO, Vec3::ZERO, 1.0)
            }
        })
    };

    let blend_patch_toward_iso = |sv: &mut [Vec3],
                                  seeds: &[usize],
                                  strength: f64,
                                  iso_cache: &mut Option<(Vec3, Vec3, f64)>| {
        if seeds.is_empty() {
            return;
        }
        let (cb, cp, s_iso) = compute_iso_params(iso_cache);
        let mut fw = vec![0.0_f64; n];
        let mut nw = vec![0.0_f64; n];
        let mut mk = vec![false; n];
        let mut sd = vec![false; n];
        let mut nd: Vec<usize> = Vec::new();
        for &v in seeds {
            if sv_base[v].y >= ctx_base.neck_cut_y && !mk[v] {
                mk[v] = true;
                sd[v] = true;
                fw[v] = 1.0;
                nd.push(v);
            }
        }
        for _ in 0..2 {
            let cl = nd.len();
            for idx in 0..cl {
                let u = nd[idx];
                for &nb in &ctx_base.adj_head[u] {
                    if !mk[nb] && sv_base[nb].y >= ctx_base.neck_cut_y {
                        mk[nb] = true;
                        nd.push(nb);
                    }
                }
            }
            for &u in &nd {
                if sd[u] {
                    nw[u] = 1.0;
                } else {
                    let nbs = &ctx_base.adj_head[u];
                    let avg = if nbs.is_empty() {
                        0.0
                    } else {
                        nbs.iter().map(|&nb| fw[nb]).sum::<f64>() / (nbs.len() as f64)
                    };
                    nw[u] = 0.35 * fw[u] + 0.65 * avg;
                }
            }
            for &u in &nd {
                fw[u] = nw[u];
                nw[u] = 0.0;
            }
        }
        for &u in &nd {
            let a = (strength * fw[u]).clamp(0.0, 1.0);
            if a > 1e-4 {
                let p_iso = cp.add(sv_base[u].sub(cb).scale(s_iso));
                sv[u] = sv[u].scale(1.0 - a).add(p_iso.scale(a));
            }
        }
    };

    // Jointly converge dihedral creases, nostrils, E-line, and eye opening contours so all 4
    // rules hold simultaneously at exit.
    let dedup_head = |sv: &mut [Vec3], iso_cache: &mut Option<(Vec3, Vec3, f64)>| -> bool {
        let cell = 0.001_f64;
        let inv_c = 1.0 / cell;
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> =
            HashMap::with_capacity(ctx_base.head_verts.len());
        for &v in &ctx_base.head_verts {
            let p = sv[v];
            let key = (
                (p.x * inv_c).floor() as i32,
                (p.y * inv_c).floor() as i32,
                (p.z * inv_c).floor() as i32,
            );
            grid.entry(key).or_default().push(v);
        }
        let min_sep = 1.4e-5_f64;
        let min_sep2 = min_sep * min_sep;
        let mut bad_pairs: Vec<usize> = Vec::new();
        for &u in &ctx_base.head_verts {
            let pu = sv[u];
            let gx = (pu.x * inv_c).floor() as i32;
            let gy = (pu.y * inv_c).floor() as i32;
            let gz = (pu.z * inv_c).floor() as i32;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(bucket) = grid.get(&(gx + dx, gy + dy, gz + dz)) {
                            for &v in bucket {
                                if v <= u {
                                    continue;
                                }
                                let diff = sv[v].sub(sv[u]);
                                if diff.length_sq() < min_sep2 {
                                    bad_pairs.push(u);
                                    bad_pairs.push(v);
                                }
                            }
                        }
                    }
                }
            }
        }
        if bad_pairs.is_empty() {
            return false;
        }
        // First smoothly blend the pinched patch toward the similarity-fitted base (which has 0
        // coincidents and 0 deg crease excess), then separate any remaining sub-threshold pair.
        blend_patch_toward_iso(sv, &bad_pairs, 0.45, iso_cache);
        for chunk in bad_pairs.chunks_exact(2) {
            let (u, v) = (chunk[0], chunk[1]);
            let diff = sv[v].sub(sv[u]);
            if diff.length_sq() < min_sep2 {
                let base_dir = sv_base[v].sub(sv_base[u]);
                let bl = base_dir.length();
                let dir = if bl > 1e-8 {
                    base_dir.scale(1.0 / bl)
                } else {
                    Vec3::new(1.0, 0.0, 0.0)
                };
                let push = 0.5 * (min_sep - diff.length()) + 2e-6;
                if sv_base[u].y >= ctx_base.neck_cut_y {
                    sv[u] = sv[u].sub(dir.scale(push));
                }
                if sv_base[v].y >= ctx_base.neck_cut_y {
                    sv[v] = sv[v].add(dir.scale(push));
                }
            }
        }
        true
    };

    for round in 0..4 {
        if round > 0 {
            for fi in 0..nf {
                cur_norms[fi] = poly_face_normal(sv, &ctx_base.head_faces[fi]);
            }
            dirty_faces.clear();
        }
        let ran = run_crease_relax(
            sv,
            &mut cur_norms,
            &mut iso_cache,
            &mut shift_acc,
            &mut shift_cnt,
            &mut field_w,
            &mut next_w,
            &mut mark,
            &mut is_seed,
            &mut dirty_face,
            &mut dirty_faces,
            &mut nodes,
            &mut touched,
            if round == 0 { 160 } else { 120 },
            round == 0,
        );
        let deduped = dedup_head(sv, &mut iso_cache);
        enforce_nostrils(sv);
        enforce_lip_eline_guard(ctx_base, sv_base, sv);
        let eye_moved = relax_eye_loops(&eye_loops, sv, if round == 0 { 40 } else { 24 });
        if round >= 2 && eye_moved {
            // Eye contour and dihedral crease are competing at the same rim vertex: gently blend
            // that local rim patch toward the isotropic base fit (satisfies both rules at once).
            let mut eye_seeds: Vec<usize> = Vec::new();
            for loop_v in &eye_loops {
                if loop_v.len() < 6 {
                    continue;
                }
                let b_ang = contour_turning_angles_deg(ctx_base, sv_base, loop_v);
                let c_ang = contour_turning_angles_deg(ctx_base, sv, loop_v);
                let b_min = b_ang.iter().copied().fold(0.0_f64, f64::min);
                for (k, &vi) in loop_v.iter().enumerate() {
                    if c_ang[k] < b_min - 0.55 {
                        eye_seeds.push(vi);
                    }
                }
            }
            if !eye_seeds.is_empty() {
                blend_patch_toward_iso(sv, &eye_seeds, 0.45, &mut iso_cache);
            }
        }
        if !eye_moved && !deduped && ran == 0 {
            break;
        }
    }
    // Final joint convergence check with hysteresis on E-line (`-1.4 mm` pull target vs `-0.1 mm`
    // re-trigger threshold) so E-line and dihedral relaxation never oscillate.
    let eline_violated = |sv: &[Vec3]| -> bool {
        let (Some(&nt_i), Some(&ch_i)) = (ctx_base.lm_vert.get("nose_tip"), ctx_base.lm_vert.get("chin"))
        else {
            return false;
        };
        let nt_w = sv[nt_i];
        let ch_w = sv[ch_i];
        let dy = (nt_w.y - ch_w.y).max(0.02);
        for k in ["lip_upper", "lip_lower"] {
            if let Some(&li) = ctx_base.lm_vert.get(k) {
                let lp = sv[li];
                let t = ((lp.y - ch_w.y) / dy).clamp(-0.1, 1.1);
                let z_line = ch_w.z + t * (nt_w.z - ch_w.z);
                if lp.z > z_line - 0.0001 {
                    return true;
                }
            }
        }
        false
    };
    for fin in 0..5 {
        let dedup_pre = dedup_head(sv, &mut iso_cache);
        enforce_nostrils(sv);
        if fin == 0 || eline_violated(sv) {
            enforce_lip_eline_guard(ctx_base, sv_base, sv);
        }
        for fi in 0..nf {
            cur_norms[fi] = poly_face_normal(sv, &ctx_base.head_faces[fi]);
        }
        dirty_faces.clear();
        let ran_end = run_crease_relax(
            sv,
            &mut cur_norms,
            &mut iso_cache,
            &mut shift_acc,
            &mut shift_cnt,
            &mut field_w,
            &mut next_w,
            &mut mark,
            &mut is_seed,
            &mut dirty_face,
            &mut dirty_faces,
            &mut nodes,
            &mut touched,
            150,
            false,
        );
        let deduped = dedup_head(sv, &mut iso_cache);
        let mut eye_seeds: Vec<usize> = Vec::new();
        for loop_v in &eye_loops {
            if loop_v.len() < 6 {
                continue;
            }
            let b_ang = contour_turning_angles_deg(ctx_base, sv_base, loop_v);
            let c_ang = contour_turning_angles_deg(ctx_base, sv, loop_v);
            let b_min = b_ang.iter().copied().fold(0.0_f64, f64::min);
            for (k, &vi) in loop_v.iter().enumerate() {
                if c_ang[k] < b_min - 0.70 {
                    eye_seeds.push(vi);
                }
            }
        }
        if !eye_seeds.is_empty() {
            blend_patch_toward_iso(sv, &eye_seeds, if fin == 0 { 0.45 } else { 0.65 }, &mut iso_cache);
            let _ = relax_eye_loops(&eye_loops, sv, 16);
            continue;
        }
        if eline_violated(sv) {
            if fin >= 2 {
                let mut lip_seeds = Vec::new();
                for k in ["lip_upper", "lip_lower"] {
                    if let Some(&li) = ctx_base.lm_vert.get(k) {
                        lip_seeds.push(li);
                    }
                }
                blend_patch_toward_iso(sv, &lip_seeds, 0.45, &mut iso_cache);
            }
            enforce_lip_eline_guard(ctx_base, sv_base, sv);
            if fin < 4 {
                continue;
            }
            for fi in 0..nf {
                cur_norms[fi] = poly_face_normal(sv, &ctx_base.head_faces[fi]);
            }
            dirty_faces.clear();
            let _ = run_crease_relax(
                sv,
                &mut cur_norms,
                &mut iso_cache,
                &mut shift_acc,
                &mut shift_cnt,
                &mut field_w,
                &mut next_w,
                &mut mark,
                &mut is_seed,
                &mut dirty_face,
                &mut dirty_faces,
                &mut nodes,
                &mut touched,
                140,
                false,
            );
        }
        if !deduped && !dedup_pre && ran_end < 150 {
            break;
        }
        if !deduped && ran_end == 0 {
            break;
        }
    }
}

/// Public look-guard audit measurements for a face mix compared against its raw base face.
#[derive(Debug, Clone, Copy)]
pub struct FaceMixLookAudit {
    /// Maximum dihedral-angle sharpening (degrees) beyond the base face's sharpest dihedral at
    /// that spot, across all moved outer-skin head edges (`<= 0.0` means no new sharp crease).
    pub max_crease_excess_deg: f64,
    /// Maximum forward overshoot (mm) of `lip_upper` or `lip_lower` in front of the profile
    /// line from `nose_tip` to `chin` (`<= 0.0` means lips stay behind the line).
    pub lip_eline_overshoot_mm: f64,
    /// Maximum reflex turning-angle sharpening (degrees) on either eye's opening contour beyond
    /// the base eye's sharpest reflex corner (`<= 0.0` means no new reflex corners).
    pub eye_reflex_excess_deg: f64,
    /// Minimum ratio of current nostril opening width/clearance to base (`>= 0.60` means open).
    pub min_nostril_open_ratio: f64,
}

/// Audit a mixed face against its base face on all 4 Round 3 look-guard rules.
pub fn audit_face_mix_look(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    base_sv: &[Vec3],
    mix_sv: &[Vec3],
    sf: &[Vec<usize>],
    body_point_ids: &[u32],
    base_joints: &HashMap<String, Vec3>,
    levels: usize,
    data: &PersonBodyData,
) -> FaceMixLookAudit {
    let ctx = build_face_ctx(cage_nv, cage_faces, base_sv, sf, body_point_ids, base_joints, levels, data);
    let n = base_sv.len();

    // 1. Local dihedral crease excess over base's sharpest dihedral at that spot (above neck seam).
    let nf = ctx.head_faces.len();
    let mut face_edge_map: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(nf * 2);
    for (fi, f) in ctx.head_faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            face_edge_map
                .entry(canon_edge(f[k], f[(k + 1) % m]))
                .or_default()
                .push(fi);
        }
    }
    let mut vert_min_d = vec![1.0_f64; n];
    let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
    for (&(a, b), fis) in &face_edge_map {
        if fis.len() != 2 {
            continue;
        }
        let (f0, f1) = (fis[0], fis[1]);
        if ctx.base_face_norms[f0].length_sq() <= 0.5 || ctx.base_face_norms[f1].length_sq() <= 0.5 {
            continue;
        }
        let d_base = ctx.base_face_norms[f0].dot(ctx.base_face_norms[f1]).clamp(-1.0, 1.0);
        if d_base < vert_min_d[a] {
            vert_min_d[a] = d_base;
        }
        if d_base < vert_min_d[b] {
            vert_min_d[b] = d_base;
        }
        pairs.push((f0, f1, d_base));
    }
    let mut spot_min_d = vert_min_d.clone();
    for &i in &ctx.head_verts {
        let mut md = vert_min_d[i];
        for &nb in &ctx.adj_head[i] {
            if vert_min_d[nb] < md {
                md = vert_min_d[nb];
            }
        }
        spot_min_d[i] = md;
    }
    let mix_norms: Vec<Vec3> = ctx
        .head_faces
        .iter()
        .map(|f| poly_face_normal(mix_sv, f))
        .collect();
    let mut max_crease_excess_deg = 0.0_f64;
    for (f0, f1, d_base) in pairs {
        if !ctx.head_faces[f0]
            .iter()
            .chain(ctx.head_faces[f1].iter())
            .all(|&v| base_sv[v].y >= ctx.neck_cut_y)
        {
            continue;
        }
        let mut d_allow = d_base;
        for &v in ctx.head_faces[f0].iter().chain(ctx.head_faces[f1].iter()) {
            if spot_min_d[v] < d_allow {
                d_allow = spot_min_d[v];
            }
        }
        let d_cur = mix_norms[f0].dot(mix_norms[f1]).clamp(-1.0, 1.0);
        if d_cur < d_allow {
            let excess = d_cur.acos().to_degrees() - d_allow.acos().to_degrees();
            if excess > max_crease_excess_deg {
                max_crease_excess_deg = excess;
            }
        }
    }

    // 2. Lip E-line overshoot (mm) relative to `nose_tip -> chin`.
    let mut lip_eline_overshoot_mm = -999.0_f64;
    if let (Some(&nt_i), Some(&ch_i)) = (ctx.lm_vert.get("nose_tip"), ctx.lm_vert.get("chin")) {
        let nt_w = mix_sv[nt_i];
        let ch_w = mix_sv[ch_i];
        let dy = (nt_w.y - ch_w.y).max(0.02);
        for k in ["lip_upper", "lip_lower"] {
            if let Some(&li) = ctx.lm_vert.get(k) {
                let lp = mix_sv[li];
                let t = ((lp.y - ch_w.y) / dy).clamp(-0.1, 1.1);
                let z_line = ch_w.z + t * (nt_w.z - ch_w.z);
                let ov = (lp.z - z_line) * 1000.0;
                if ov > lip_eline_overshoot_mm {
                    lip_eline_overshoot_mm = ov;
                }
            }
        }
    }

    // 3. Eye opening contour reflex corner excess (degrees).
    let eye_loops = extract_eye_opening_loops(&ctx, base_sv);
    let mut eye_reflex_excess_deg = 0.0_f64;
    for loop_v in &eye_loops {
        if loop_v.len() < 6 {
            continue;
        }
        let b_ang = contour_turning_angles_deg(&ctx, base_sv, loop_v);
        let c_ang = contour_turning_angles_deg(&ctx, mix_sv, loop_v);
        let base_min = b_ang.iter().copied().fold(0.0_f64, f64::min);
        let cur_min = c_ang.iter().copied().fold(0.0_f64, f64::min);
        if cur_min < base_min {
            let ex = base_min - cur_min;
            if ex > eye_reflex_excess_deg {
                eye_reflex_excess_deg = ex;
            }
        }
    }

    // 4. Nostril open ratio.
    let mut min_nostril_open_ratio = 1.0_f64;
    if let (Some(&nt_i), Some(&nsl_i), Some(&nsr_i)) = (
        ctx.lm_vert.get("nose_tip"),
        ctx.lm_vert.get("nostril_l"),
        ctx.lm_vert.get("nostril_r"),
    ) {
        let base_gl = (base_sv[nsl_i].x - base_sv[nt_i].x).max(1e-4);
        let base_gr = (base_sv[nt_i].x - base_sv[nsr_i].x).max(1e-4);
        let base_sp = (base_sv[nsl_i].x - base_sv[nsr_i].x).max(2e-4);
        let rl = (mix_sv[nsl_i].x - mix_sv[nt_i].x) / base_gl;
        let rr = (mix_sv[nt_i].x - mix_sv[nsr_i].x) / base_gr;
        let rs = (mix_sv[nsl_i].x - mix_sv[nsr_i].x) / base_sp;
        min_nostril_open_ratio = rl.min(rr).min(rs);
    }

    FaceMixLookAudit {
        max_crease_excess_deg,
        lip_eline_overshoot_mm,
        eye_reflex_excess_deg,
        min_nostril_open_ratio,
    }
}

/// Build the base-face guard context from `base_sv` and `base_joints`, computing exact base
/// landmarks while reusing `ctx`'s adjacency & main component so `eye_loops`, `lm_vert`,
/// `neck_cut_y`, and `head_faces` match `audit_face_mix_look` identically.
#[allow(clippy::too_many_arguments)]
fn build_base_guard_ctx(
    ctx: &FaceCtx,
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    base_sv: &[Vec3],
    sf: &[Vec<usize>],
    body_point_ids: &[u32],
    base_joints: &HashMap<String, Vec3>,
    levels: usize,
    data: &PersonBodyData,
) -> FaceCtx {
    let le = base_joints.get("l-eye").copied().unwrap_or(ctx.origin);
    let re = base_joints.get("r-eye").copied().unwrap_or(ctx.origin);
    let neck_j = base_joints
        .get("neck")
        .copied()
        .unwrap_or(Vec3::new(0.0, ctx.neck_cut_y - 0.01 * ctx.hs, 0.0));
    let origin = le.add(re).scale(0.5);
    let ex = {
        let d = le.sub(re);
        let l = d.length();
        if l > 1e-9 { d.scale(1.0 / l) } else { ctx.ex }
    };
    let ey = {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let u = up.sub(ex.scale(up.dot(ex)));
        let l = u.length();
        if l > 1e-9 { u.scale(1.0 / l) } else { up }
    };
    let ez = {
        let f = ex.cross(ey);
        let l = f.length();
        if l > 1e-9 { f.scale(1.0 / l) } else { ctx.ez }
    };
    let base_lm = find_face_landmarks(
        cage_nv,
        cage_faces,
        base_sv,
        sf,
        body_point_ids,
        base_joints,
        levels,
        data,
    );
    let bp_to_idx: HashMap<u32, usize> = body_point_ids
        .iter()
        .enumerate()
        .map(|(i, &bp)| (bp, i))
        .collect();
    let mut lm_local = HashMap::with_capacity(base_lm.len());
    let mut lm_vert = HashMap::with_capacity(base_lm.len());
    for (k, v) in &base_lm {
        let d = v.point.sub(origin);
        lm_local.insert(k.clone(), Vec3::new(d.dot(ex), d.dot(ey), d.dot(ez)));
        if let Some(&vi) = bp_to_idx.get(&v.body_point) {
            lm_vert.insert(k.clone(), vi);
        }
    }
    let chin_y = base_lm
        .get("chin")
        .map(|l| l.point.y)
        .unwrap_or(neck_j.y + 0.04);
    let mut y_max = f64::NEG_INFINITY;
    for p in base_sv {
        if p.y > y_max {
            y_max = p.y;
        }
    }
    let fh = (y_max - chin_y).max(0.11);
    let hs = (fh / 0.225).clamp(0.55, 1.35);
    let neck_cut_y = neck_j.y + 0.010 * hs;
    let head_verts: Vec<usize> = (0..base_sv.len())
        .filter(|&i| ctx.main_comp[i] && base_sv[i].y >= neck_cut_y)
        .collect();
    let in_head: Vec<bool> = (0..base_sv.len())
        .map(|i| ctx.main_comp[i] && base_sv[i].y >= neck_cut_y - 0.020 * hs)
        .collect();
    let mut head_faces = Vec::new();
    let mut base_face_norms = Vec::new();
    for f in sf {
        if f.len() < 3 || !f.iter().any(|&vi| in_head[vi]) {
            continue;
        }
        head_faces.push(f.clone());
        base_face_norms.push(poly_face_normal(base_sv, f));
    }
    FaceCtx {
        origin,
        ex,
        ey,
        ez,
        fh,
        hs,
        levels: ctx.levels,
        neck_cut_y,
        main_comp: Vec::new(),
        sreg: Vec::new(),
        r_ear_l: ctx.r_ear_l,
        r_ear_r: ctx.r_ear_r,
        lm_local,
        lm_vert,
        head_verts,
        head_faces,
        base_face_norms,
        head_tris: Vec::new(),
        base_tri_norms: Vec::new(),
        adj_head: ctx.adj_head.clone(),
        is_eye_socket_v: ctx.is_eye_socket_v.clone(),
        has_f1_ear: ctx.has_f1_ear,
        ear_pinna_w: ctx.ear_pinna_w.clone(),
    }
}

/// Apply all active Stage B fine face dials on the subdivided surface and synchronize face joints.
/// When `base_ref` (`Some((sv_base, base_joints))`) is provided on multi-dial mixes, the Round 3
/// Mix Look Guard evaluates creases, eye contours, lip E-line, and nostril openness directly
/// against the raw unmodified base face.
#[allow(clippy::too_many_arguments)]
pub fn apply_face_dials_surface(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    sv: &mut [Vec3],
    sf: &[Vec<usize>],
    body_point_ids: &[u32],
    joints: &mut HashMap<String, Vec3>,
    levels: usize,
    data: &PersonBodyData,
    regions: &BTreeMap<String, RegionDial>,
    base_ref: Option<(&[Vec3], &HashMap<String, Vec3>)>,
) {
    if !has_face_surface_dials(regions) {
        return;
    }
    let ctx = build_face_ctx(cage_nv, cage_faces, sv, sf, body_point_ids, joints, levels, data);
    let sv_pre = sv.to_vec();

    let has_mix_collision = has_face_mix_collision(regions);
    let damped_regions;
    let eff_regions = if has_mix_collision {
        damped_regions = damp_face_mix_dials(regions);
        &damped_regions
    } else {
        regions
    };

    // Group 1: Eyes and Brows
    apply_eye_dials(&ctx, sv, joints, eff_regions);
    apply_brow_dials(&ctx, sv, eff_regions);
    // Group 2: Nose (bridge, tip, nostrils, plus coarse width/length)
    apply_nose_dials(&ctx, sv, eff_regions);
    // Group 3: Mouth and Lips (`lips.fullness`, `lip_upper`, `lip_lower`, `mouth_corners`, `mouth.width`)
    apply_mouth_lip_dials(&ctx, sv, joints, eff_regions);
    // Group 4: Chin, Jaw (`jaw.width`, `jaw.square`), and Cheekbones
    apply_chin_jaw_cheekbone_dials(&ctx, sv, joints, eff_regions);
    // Group 5: Ears (`ears.flare`, `ears.angle`, `ear_lobes`, `ear_tips`)
    apply_ear_dials(&ctx, sv, eff_regions);
    // Group 6: Forehead (`forehead.length`)
    apply_forehead_dials(&ctx, sv, eff_regions);

    let ctx_base_owned = if has_mix_collision {
        base_ref.map(|(bsv, bj)| {
            build_base_guard_ctx(&ctx, cage_nv, cage_faces, bsv, sf, body_point_ids, bj, levels, data)
        })
    } else {
        None
    };
    let (guard_ctx, guard_sv): (&FaceCtx, &[Vec3]) = match (&ctx_base_owned, base_ref) {
        (Some(cb), Some((bsv, _))) => (cb, bsv),
        _ => (&ctx, &sv_pre),
    };

    // Guarantee 0 new folds / turned faces first. At `levels == 0` (`detail="low"`), also
    // enforce strictly positive sub-triangle normals so coarse cage sweeps have 0 turned tris.
    polish_head_surface(&ctx, &sv_pre, sv, levels == 0, 0.02);

    // On colliding multi-dial mixes, alternate self-intersection resolution with the 4-rule Mix Look
    // Guard so the final surface exits with BOTH 0 clean-skin crossings AND 0 look-guard violations.
    let active_regions = regions.values().filter(|d| !d.is_identity()).count();
    if has_mix_collision {
        if active_regions >= 4 {
            let mut clean_after_guard = false;
            for cycle in 0..4 {
                let mut had_cross = false;
                let max_passes = if cycle == 0 { 4 } else { 2 };
                for pass in 0..max_passes {
                    let changed = resolve_head_self_intersections(
                        &ctx,
                        &sv_pre,
                        sv,
                        if cycle == 0 && pass == 0 { 24 } else { 14 },
                        pass == 0,
                    );
                    if !changed {
                        break;
                    }
                    had_cross = true;
                    polish_head_surface(&ctx, &sv_pre, sv, levels == 0, 0.02);
                }
                if cycle > 0 && !had_cross {
                    clean_after_guard = true;
                    break;
                }
                apply_face_mix_look_guard(guard_ctx, guard_sv, &sv_pre, sv);
            }
            if !clean_after_guard {
                // Rare ping-pong fallback (crossing vs crease competing between `sv_pre` and `guard_sv`):
                // retract crossing patches toward the isotropic similarity fit of `guard_sv` (which
                // has simultaneously 0.00 deg crease excess and 0.00 mm outer-skin crossings).
                let mut cb = Vec3::ZERO;
                let mut cp = Vec3::ZERO;
                let mut cnt = 0usize;
                for &v in &ctx.head_verts {
                    if guard_sv[v].y >= ctx.neck_cut_y {
                        cb = cb.add(guard_sv[v]);
                        cp = cp.add(sv_pre[v]);
                        cnt += 1;
                    }
                }
                let mut sv_iso = sv_pre.clone();
                if cnt > 8 {
                    cb = cb.scale(1.0 / (cnt as f64));
                    cp = cp.scale(1.0 / (cnt as f64));
                    let mut rb = 0.0;
                    let mut rp = 0.0;
                    for &v in &ctx.head_verts {
                        if guard_sv[v].y >= ctx.neck_cut_y {
                            rb += guard_sv[v].sub(cb).length_sq();
                            rp += sv_pre[v].sub(cp).length_sq();
                        }
                    }
                    let s_iso = if rb > 1e-10 { (rp / rb).sqrt().clamp(0.75, 1.30) } else { 1.0 };
                    for &v in &ctx.head_verts {
                        if guard_sv[v].y >= ctx.neck_cut_y {
                            sv_iso[v] = cp.add(guard_sv[v].sub(cb).scale(s_iso));
                        }
                    }
                }
                for _ in 0..3 {
                    let mut resolved = false;
                    for pass in 0..2 {
                        if !resolve_head_self_intersections(&ctx, &sv_iso, sv, 18, pass == 0) {
                            break;
                        }
                        resolved = true;
                        polish_head_surface(guard_ctx, &sv_iso, sv, levels == 0, 0.02);
                    }
                    if !resolved {
                        break;
                    }
                    apply_face_mix_look_guard(guard_ctx, guard_sv, &sv_pre, sv);
                }
            }
        } else {
            apply_face_mix_look_guard(guard_ctx, guard_sv, &sv_pre, sv);
        }
    } else if active_regions >= 4 {
        for pass in 0..6 {
            let changed = resolve_head_self_intersections(
                &ctx,
                &sv_pre,
                sv,
                if pass == 0 { 28 } else { 18 },
                pass == 0 || pass >= 2,
            );
            if !changed {
                break;
            }
            polish_head_surface(&ctx, &sv_pre, sv, pass < 6 || levels == 0, if levels == 0 { 0.02 } else { -0.05 });
        }
    }
}
