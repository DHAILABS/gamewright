use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use crate::material::MaterialSpec;
use crate::math::{Color, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::rock::quantize_pos;
use crate::scene::{
    Asset, ChipRole, Group, Part, PartKind, Primitive, SceneMesh, SceneNode, Triangle,
};
use crate::smooth::compute_smooth_normals;
use crate::texture::TextureSpec;
use crate::toon::DetailTag;

/// Minimum triangle count for any closed 3D solid (a tetrahedron).
pub const MIN_REDUCE_TRIANGLES: usize = 4;

// ---------------------------------------------------------------------------
// Symmetric 4x4 Quadric Error Metric (Garland-Heckbert)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct Quadric {
    // Upper triangle of symmetric 4x4 matrix:
    // [a00 a01 a02 a03]
    // [a01 a11 a12 a13]
    // [a02 a12 a22 a23]
    // [a03 a13 a23 a33]
    q: [f64; 10],
}

impl Quadric {
    #[inline]
    fn from_plane(n: Vec3, d: f64, weight: f64) -> Self {
        let a = n.x;
        let b = n.y;
        let c = n.z;
        Self {
            q: [
                a * a * weight,
                a * b * weight,
                a * c * weight,
                a * d * weight,
                b * b * weight,
                b * c * weight,
                b * d * weight,
                c * c * weight,
                c * d * weight,
                d * d * weight,
            ],
        }
    }

    #[inline]
    fn add(self, other: Self) -> Self {
        let mut out = [0.0_f64; 10];
        for i in 0..10 {
            out[i] = self.q[i] + other.q[i];
        }
        Self { q: out }
    }

    #[inline]
    fn add_assign(&mut self, other: Self) {
        for i in 0..10 {
            self.q[i] += other.q[i];
        }
    }

    #[inline]
    fn eval(&self, p: Vec3) -> f64 {
        let x = p.x;
        let y = p.y;
        let z = p.z;
        let q = &self.q;
        let v = q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9];
        v.max(0.0)
    }

    /// Attempt to solve the 3x3 linear system `Q_3x3 * p = -q_0..3` for the optimal contraction point.
    fn optimal_point(&self) -> Option<Vec3> {
        let q = &self.q;
        let a00 = q[0];
        let a01 = q[1];
        let a02 = q[2];
        let a11 = q[4];
        let a12 = q[5];
        let a22 = q[7];

        let det = a00 * (a11 * a22 - a12 * a12)
            - a01 * (a01 * a22 - a12 * a02)
            + a02 * (a01 * a12 - a11 * a02);
        let trace = (a00 + a11 + a22).abs();
        let min_det = (trace * trace * trace * 1e-7).max(1e-12);
        if !det.is_finite() || det.abs() < min_det {
            return None;
        }
        let inv_det = 1.0 / det;
        let b0 = -q[3];
        let b1 = -q[6];
        let b2 = -q[8];

        let c00 = a11 * a22 - a12 * a12;
        let c01 = -(a01 * a22 - a12 * a02);
        let c02 = a01 * a12 - a11 * a02;
        let c11 = a00 * a22 - a02 * a02;
        let c12 = -(a00 * a12 - a01 * a02);
        let c22 = a00 * a11 - a01 * a01;

        let x = (c00 * b0 + c01 * b1 + c02 * b2) * inv_det;
        let y = (c01 * b0 + c11 * b1 + c12 * b2) * inv_det;
        let z = (c02 * b0 + c12 * b1 + c22 * b2) * inv_det;
        if x.is_finite() && y.is_finite() && z.is_finite() {
            Some(Vec3::new(x, y, z))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct HeapCandidate {
    cost: f64,
    u: usize,
    v: usize,
    ver_u: u32,
    ver_v: u32,
    pos: Vec3,
}

impl PartialEq for HeapCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost && self.u == other.u && self.v == other.v
    }
}
impl Eq for HeapCandidate {}

impl PartialOrd for HeapCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by cost, deterministic tie-breaking by (u, v).
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.u.cmp(&self.u))
            .then_with(|| other.v.cmp(&self.v))
    }
}

#[derive(Clone)]
struct SimpTri {
    v: [usize; 3],
    alive: bool,
    color_idx: usize,
    vertex_colors: Option<[[f32; 3]; 3]>,
    uv: [[f64; 2]; 3],
    texture_idx: Option<usize>,
    material_idx: Option<usize>,
    chip_role: ChipRole,
    /// Index of the input triangle this one started as (its UVs and colours are that triangle's).
    orig: usize,
}

/// Where the triangles of a reduction came from, so data stored per triangle (skin weights, morph
/// deltas, cover blends) can follow them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QemTrace {
    /// For each output triangle, the input triangle it started as.
    pub tri_origin: Vec<usize>,
    /// For each output corner, the input corner `(triangle, corner)` it stands for: of all the
    /// input corners merged into its vertex, the one nearest where the vertex ended up. Corners
    /// that meet in the output share one input corner, so they keep meeting when the part bends.
    pub corner_origin: Vec<[(usize, usize); 3]>,
}

/// Quadric edge-collapse simplification preserving watertight closed topology, colour/UV seams,
/// and outer silhouette.
pub fn simplify_triangles_qem(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    target_tris: usize,
) -> (Vec<Triangle>, Vec<Option<usize>>) {
    let (t, m, _) = simplify_triangles_qem_with(tris, tri_mats, target_tris, &[0.35, 0.05, -0.50]);
    (t, m)
}

/// QEM simplification that never relaxes its normal check below `min_normal_dot`, so it may stop
/// short of `target_tris` rather than fold a face (used for flat-shaded parts, where a fold shows).
pub fn simplify_triangles_qem_strict(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    target_tris: usize,
    min_normal_dot: f64,
) -> (Vec<Triangle>, Vec<Option<usize>>) {
    let (t, m, _) = simplify_triangles_qem_with(tris, tri_mats, target_tris, &[min_normal_dot]);
    (t, m)
}

/// [`simplify_triangles_qem`] (with `strict` `None`) or [`simplify_triangles_qem_strict`] (with
/// `Some(min_normal_dot)`), returning the same triangles plus where each came from.
pub fn simplify_triangles_qem_traced(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    target_tris: usize,
    strict: Option<f64>,
) -> (Vec<Triangle>, Vec<Option<usize>>, QemTrace) {
    match strict {
        None => simplify_triangles_qem_with(tris, tri_mats, target_tris, &[0.35, 0.05, -0.50]),
        Some(d) => simplify_triangles_qem_with(tris, tri_mats, target_tris, &[d]),
    }
}

fn simplify_triangles_qem_with(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    target_tris: usize,
    pass_normal_dots: &[f64],
) -> (Vec<Triangle>, Vec<Option<usize>>, QemTrace) {
    let has_mats = !tri_mats.is_empty();
    if tris.len() <= target_tris || tris.len() <= MIN_REDUCE_TRIANGLES {
        let trace = QemTrace {
            tri_origin: (0..tris.len()).collect(),
            corner_origin: (0..tris.len()).map(|ti| [(ti, 0), (ti, 1), (ti, 2)]).collect(),
        };
        return (tris.to_vec(), tri_mats.to_vec(), trace);
    }

    // 1. Weld coincident 3D vertices so closed meshes stay strictly watertight.
    let mut key_to_vid: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(tris.len());
    let mut positions: Vec<Vec3> = Vec::new();
    let mut simp_tris: Vec<SimpTri> = Vec::with_capacity(tris.len());
    // For each welded vertex, the input corner `(triangle, corner)` that stands for it.
    let mut rep: Vec<(usize, usize)> = Vec::new();

    for (ti, tri) in tris.iter().enumerate() {
        let mut vids = [0_usize; 3];
        for k in 0..3 {
            let key = quantize_pos(tri.v[k]);
            let id = *key_to_vid.entry(key).or_insert_with(|| {
                let nid = positions.len();
                positions.push(tri.v[k]);
                rep.push((ti, k));
                nid
            });
            vids[k] = id;
        }
        if vids[0] == vids[1] || vids[1] == vids[2] || vids[2] == vids[0] {
            continue;
        }
        simp_tris.push(SimpTri {
            v: vids,
            alive: true,
            color_idx: tri.color_idx,
            vertex_colors: tri.vertex_colors,
            uv: tri.uv,
            texture_idx: tri.texture_idx,
            material_idx: if has_mats {
                tri_mats.get(ti).copied().flatten()
            } else {
                None
            },
            chip_role: tri.chip_role,
            orig: ti,
        });
    }

    let n_verts = positions.len();
    let mut live_tris = simp_tris.len();
    if live_tris <= target_tris {
        return rebuild_triangles(&positions, &simp_tris, has_mats, &rep);
    }

    // 2. Build vertex -> incident triangles adjacency and edge map for seam detection.
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(live_tris * 2);

    for (ti, st) in simp_tris.iter().enumerate() {
        for e in 0..3 {
            let a = st.v[e];
            let b = st.v[(e + 1) % 3];
            v_tris[a].push(ti);
            let ek = if a < b { (a, b) } else { (b, a) };
            edge_tris.entry(ek).or_default().push(ti);
        }
    }

    // 3. Accumulate area-weighted face quadrics and boundary/seam/crease preservation quadrics.
    let mut quadrics = vec![Quadric::default(); n_verts];
    for st in &simp_tris {
        let p0 = positions[st.v[0]];
        let p1 = positions[st.v[1]];
        let p2 = positions[st.v[2]];
        let cross = p1.sub(p0).cross(p2.sub(p0));
        let len = cross.length();
        if len <= 1e-14 {
            continue;
        }
        let area = 0.5 * len;
        let n = cross.scale(1.0 / len);
        let d = -n.dot(p0);
        // Area-weighted face plane quadric preserves large flat faces & outer silhouette.
        let q = Quadric::from_plane(n, d, area.max(1e-6));
        quadrics[st.v[0]].add_assign(q);
        quadrics[st.v[1]].add_assign(q);
        quadrics[st.v[2]].add_assign(q);
    }

    let mut is_seam_vert = vec![false; n_verts];
    let mut is_boundary_vert = vec![false; n_verts];

    let mut sorted_edge_keys: Vec<(usize, usize)> = edge_tris.keys().copied().collect();
    sorted_edge_keys.sort_unstable();

    // Only treat smooth UV seams as linear seam chains (e.g. a cylinder's back seam). On an
    // already-reduced or faceted mesh, stale per-corner UVs span most interior edges and would
    // otherwise inject perpendicular planes everywhere and shrink the mesh inward.
    let mut smooth_uv_seam_count = 0_usize;
    for &(a, b) in &sorted_edge_keys {
        let incident = &edge_tris[&(a, b)];
        if incident.len() == 2 {
            let ta = &simp_tris[incident[0]];
            let tb = &simp_tris[incident[1]];
            if !edges_share_uv(ta, tb, a, b)
                && tri_normal(&positions, ta).dot(tri_normal(&positions, tb)) > 0.85
            {
                smooth_uv_seam_count += 1;
            }
        }
    }
    let keep_uv_seams = smooth_uv_seam_count * 6 < sorted_edge_keys.len().max(1);

    for &(a, b) in &sorted_edge_keys {
        let incident = &edge_tris[&(a, b)];
        let pa = positions[a];
        let pb = positions[b];
        let edge_vec = pb.sub(pa);
        let edge_len = edge_vec.length();
        if edge_len <= 1e-12 {
            continue;
        }

        if incident.len() == 1 {
            // Open boundary edge: strong perpendicular plane preserves open rims.
            is_boundary_vert[a] = true;
            is_boundary_vert[b] = true;
            is_seam_vert[a] = true;
            is_seam_vert[b] = true;
            let n = tri_normal(&positions, &simp_tris[incident[0]]);
            let perp = edge_vec.cross(n).normalize();
            if perp.length_sq() > 0.5 {
                let q = Quadric::from_plane(perp, -perp.dot(pa), edge_len * 40.0);
                quadrics[a].add_assign(q);
                quadrics[b].add_assign(q);
            }
        } else if incident.len() == 2 {
            let ta = &simp_tris[incident[0]];
            let tb = &simp_tris[incident[1]];
            let color_seam = ta.color_idx != tb.color_idx
                || ta.texture_idx != tb.texture_idx
                || ta.material_idx != tb.material_idx;
            let uv_seam = keep_uv_seams && !edges_share_uv(ta, tb, a, b);
            let na = tri_normal(&positions, ta);
            let nb = tri_normal(&positions, tb);

            let weight = if color_seam {
                18.0 * edge_len
            } else if uv_seam && na.dot(nb) > 0.85 {
                // Smooth-surface UV seam (e.g. cylinder back seam): area-scaled gentle weight
                // keeps the seam straight without pulling curved silhouettes inward.
                0.15 * edge_len * edge_len
            } else {
                0.0
            };

            if color_seam {
                is_seam_vert[a] = true;
                is_seam_vert[b] = true;
            }
            if weight > 0.0 {
                let avg_n = na.add(nb).normalize();
                let perp = edge_vec.cross(if avg_n.length_sq() > 0.25 { avg_n } else { na }).normalize();
                if perp.length_sq() > 0.5 {
                    let q = Quadric::from_plane(perp, -perp.dot(pa), weight);
                    quadrics[a].add_assign(q);
                    quadrics[b].add_assign(q);
                }
            }
        }
    }

    // 4. Priority-queue edge collapse loop (Pass 1 strict normal check, Pass 2 slightly relaxed).
    let mut v_alive = vec![true; n_verts];
    let mut v_version = vec![0_u32; n_verts];
    let mut heap: BinaryHeap<HeapCandidate> = BinaryHeap::with_capacity(edge_tris.len() * 2);

    let mut initial_edges: Vec<(usize, usize)> = edge_tris.keys().copied().collect();
    initial_edges.sort_unstable();

    for &(u, v) in &initial_edges {
        if let Some(cand) = evaluate_edge_collapse(
            u,
            v,
            &positions,
            &quadrics,
            &is_seam_vert,
            &is_boundary_vert,
            &v_version,
        ) {
            heap.push(cand);
        }
    }

    for (pass, &min_normal_dot) in pass_normal_dots.iter().enumerate() {
        if pass > 0 && live_tris > target_tris {
            // Re-seed all live edges for the relaxed pass.
            heap.clear();
            let mut live_edges: HashSet<(usize, usize)> = HashSet::new();
            for st in &simp_tris {
                if !st.alive {
                    continue;
                }
                for e in 0..3 {
                    let a = st.v[e];
                    let b = st.v[(e + 1) % 3];
                    live_edges.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
            let mut sorted_edges: Vec<(usize, usize)> = live_edges.into_iter().collect();
            sorted_edges.sort_unstable();
            for (u, v) in sorted_edges {
                if let Some(cand) = evaluate_edge_collapse(
                    u,
                    v,
                    &positions,
                    &quadrics,
                    &is_seam_vert,
                    &is_boundary_vert,
                    &v_version,
                ) {
                    heap.push(cand);
                }
            }
        }

        while live_tris > target_tris {
            let Some(cand) = heap.pop() else {
                break;
            };
            let u = cand.u;
            let v = cand.v;
            if !v_alive[u] || !v_alive[v] {
                continue;
            }
            if v_version[u] != cand.ver_u || v_version[v] != cand.ver_v {
                continue;
            }

            // Verify topological link condition + no normal flips + no degenerate surviving tris.
            let Some(collapsed_tris) =
                can_collapse_edge(u, v, cand.pos, &positions, &simp_tris, &v_tris, min_normal_dot)
            else {
                continue;
            };

            // Prevent shrinking a closed component below 4 triangles.
            if live_tris.saturating_sub(collapsed_tris.len()) < MIN_REDUCE_TRIANGLES {
                continue;
            }

            // Execute collapse: merge `v` into `u` at `cand.pos`.
            let old_u_pos = positions[u];
            let old_v_pos = positions[v];
            positions[u] = cand.pos;
            let (ru, rv) = (rep[u], rep[v]);
            if cand.pos.sub(tris[rv.0].v[rv.1]).length_sq() < cand.pos.sub(tris[ru.0].v[ru.1]).length_sq() {
                rep[u] = rv;
            }
            let qv = quadrics[v];
            quadrics[u].add_assign(qv);
            is_seam_vert[u] = is_seam_vert[u] || is_seam_vert[v];
            is_boundary_vert[u] = is_boundary_vert[u] || is_boundary_vert[v];
            v_alive[v] = false;
            v_version[u] = v_version[u].wrapping_add(1);
            v_version[v] = v_version[v].wrapping_add(1);

            for &ti in &collapsed_tris {
                if simp_tris[ti].alive {
                    simp_tris[ti].alive = false;
                    live_tris -= 1;
                }
            }

            // Redirect all surviving triangles touching `v` to `u`, interpolating UV & vertex color
            // when a triangle originally referenced `v` (weighted toward `u` by `1 - cand.t`).
            let v_inc = std::mem::take(&mut v_tris[v]);
            for ti in v_inc {
                if !simp_tris[ti].alive {
                    continue;
                }
                let st = &mut simp_tris[ti];
                for k in 0..3 {
                    if st.v[k] == v {
                        st.v[k] = u;
                    }
                }
                if st.v[0] == st.v[1] || st.v[1] == st.v[2] || st.v[2] == st.v[0] {
                    st.alive = false;
                    live_tris -= 1;
                    continue;
                }
                v_tris[u].push(ti);
            }
            // Also deduplicate & prune dead triangles from `v_tris[u]`.
            v_tris[u].retain(|&ti| simp_tris[ti].alive);
            v_tris[u].sort_unstable();
            v_tris[u].dedup();

            // Slightly adjust UVs on triangles touching `u` if they didn't sit on a UV seam?
            // Keeping vertex-bound UVs (already remapped cleanly) preserves seam boundaries;
            // general unwrapper also runs in atlas packing when `needs_general_unwrap` is set.
            let _ = (old_u_pos, old_v_pos);

            // Re-evaluate all edges incident to `u`.
            let mut nbrs: Vec<usize> = Vec::new();
            for &ti in &v_tris[u] {
                for &w in &simp_tris[ti].v {
                    if w != u && v_alive[w] {
                        nbrs.push(w);
                    }
                }
            }
            nbrs.sort_unstable();
            nbrs.dedup();
            for w in nbrs {
                let (ea, eb) = if u < w { (u, w) } else { (w, u) };
                if let Some(next_cand) = evaluate_edge_collapse(
                    ea,
                    eb,
                    &positions,
                    &quadrics,
                    &is_seam_vert,
                    &is_boundary_vert,
                    &v_version,
                ) {
                    heap.push(next_cand);
                }
            }
        }
    }

    rebuild_triangles(&positions, &simp_tris, has_mats, &rep)
}

#[inline]
fn tri_normal(positions: &[Vec3], st: &SimpTri) -> Vec3 {
    let p0 = positions[st.v[0]];
    let p1 = positions[st.v[1]];
    let p2 = positions[st.v[2]];
    let c = p1.sub(p0).cross(p2.sub(p0));
    let len = c.length();
    if len > 1e-14 {
        c.scale(1.0 / len)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}

fn edges_share_uv(ta: &SimpTri, tb: &SimpTri, a: usize, b: usize) -> bool {
    let ua_a = ta.v.iter().position(|&x| x == a).map(|k| ta.uv[k]);
    let ua_b = ta.v.iter().position(|&x| x == b).map(|k| ta.uv[k]);
    let ub_a = tb.v.iter().position(|&x| x == a).map(|k| tb.uv[k]);
    let ub_b = tb.v.iter().position(|&x| x == b).map(|k| tb.uv[k]);
    match (ua_a, ua_b, ub_a, ub_b) {
        (Some(p0), Some(p1), Some(q0), Some(q1)) => {
            (p0[0] - q0[0]).abs() < 1e-4
                && (p0[1] - q0[1]).abs() < 1e-4
                && (p1[0] - q1[0]).abs() < 1e-4
                && (p1[1] - q1[1]).abs() < 1e-4
        }
        _ => false,
    }
}

fn evaluate_edge_collapse(
    u: usize,
    v: usize,
    positions: &[Vec3],
    quadrics: &[Quadric],
    is_seam_vert: &[bool],
    is_boundary_vert: &[bool],
    v_version: &[u32],
) -> Option<HeapCandidate> {
    let pu = positions[u];
    let pv = positions[v];
    let edge_len = pv.sub(pu).length();
    if !edge_len.is_finite() {
        return None;
    }
    let q = quadrics[u].add(quadrics[v]);
    let mid = pu.add(pv).scale(0.5);

    // Choose candidate target position minimizing QEM error.
    let (mut best_p, mut best_cost, mut best_t) = if is_seam_vert[u] && !is_seam_vert[v] {
        (pu, q.eval(pu), 0.0)
    } else if is_seam_vert[v] && !is_seam_vert[u] {
        (pv, q.eval(pv), 1.0)
    } else {
        let cu = q.eval(pu);
        let cv = q.eval(pv);
        let cm = q.eval(mid);
        let mut bp = mid;
        let mut bc = cm;
        let mut bt = 0.5;
        if cu < bc {
            bp = pu;
            bc = cu;
            bt = 0.0;
        }
        if cv < bc {
            bp = pv;
            bc = cv;
            bt = 1.0;
        }
        if !is_boundary_vert[u] && !is_boundary_vert[v] {
            if let Some(opt) = q.optimal_point() {
                if opt.sub(mid).length() <= (edge_len * 1.5).max(0.025) {
                    let co = q.eval(opt);
                    if co < bc {
                        bp = opt;
                        bc = co;
                        let denom = edge_len.max(1e-9);
                        bt = (opt.sub(pu).dot(pv.sub(pu)) / (denom * denom)).clamp(0.0, 1.0);
                    }
                }
            }
        }
        (bp, bc, bt)
    };

    // Slight preference against collapsing edges linking two separate boundary/seam vertices
    // unless their quadric error is genuinely tiny.
    if is_seam_vert[u] && is_seam_vert[v] {
        best_cost += 1e-7;
    }
    // Tiny edge-length tie-breaker keeps triangles well-proportioned on flat/spherical meshes.
    best_cost += 1e-9 * edge_len * edge_len;
    if !best_cost.is_finite() {
        return None;
    }
    let _ = (&mut best_p, &mut best_t);
    Some(HeapCandidate {
        cost: best_cost,
        u,
        v,
        ver_u: v_version[u],
        ver_v: v_version[v],
        pos: best_p,
    })
}

/// Check the exact 2-manifold link condition and normal-flip guard for collapsing `(u, v) -> pos`.
/// Returns the list of triangles sharing edge `(u, v)` (which will be removed) if safe.
fn can_collapse_edge(
    u: usize,
    v: usize,
    new_pos: Vec3,
    positions: &[Vec3],
    simp_tris: &[SimpTri],
    v_tris: &[Vec<usize>],
    min_normal_dot: f64,
) -> Option<Vec<usize>> {
    // 1. Collect triangles shared by both `u` and `v`, and 1-ring neighbor lists N(u), N(v)
    //    using small Vecs (typical degree 6-8) for fast, allocation-light checks.
    let mut nu: Vec<usize> = Vec::with_capacity(12);
    let mut nv: Vec<usize> = Vec::with_capacity(12);
    let mut shared_tris: Vec<usize> = Vec::with_capacity(2);
    let mut opp_verts: Vec<usize> = Vec::with_capacity(2);

    for &ti in &v_tris[u] {
        let st = &simp_tris[ti];
        if !st.alive {
            continue;
        }
        let has_v = st.v[0] == v || st.v[1] == v || st.v[2] == v;
        for &w in &st.v {
            if w != u && !nu.contains(&w) {
                nu.push(w);
            }
            if has_v && w != u && w != v && !opp_verts.contains(&w) {
                opp_verts.push(w);
            }
        }
        if has_v {
            shared_tris.push(ti);
        }
    }

    if shared_tris.is_empty() || shared_tris.len() > 2 {
        return None;
    }

    for &ti in &v_tris[v] {
        let st = &simp_tris[ti];
        if !st.alive {
            continue;
        }
        for &w in &st.v {
            if w != v && !nv.contains(&w) {
                nv.push(w);
            }
        }
    }

    // Exact manifold link condition: `N(u) ∩ N(v)` must equal the exact opposite vertices of the
    // triangles sharing edge `(u, v)` (`|opp_verts| == shared_tris.len()`).
    let mut common_count = 0_usize;
    for &w in &nu {
        if nv.contains(&w) {
            if !opp_verts.contains(&w) {
                return None;
            }
            common_count += 1;
        }
    }
    if common_count != opp_verts.len() || common_count != shared_tris.len() {
        return None;
    }

    // Prevent collapsing a tetrahedron into 2 back-to-back triangles!
    if common_count == 2 && nu.len() <= 3 && nv.len() <= 3 {
        return None;
    }

    // 2. Normal-flip and degenerate-area guard on all surviving triangles touching `u` or `v`.
    let check_tri = |ti: usize| -> bool {
        let st = &simp_tris[ti];
        if !st.alive {
            return true;
        }
        let has_u = st.v[0] == u || st.v[1] == u || st.v[2] == u;
        let has_v = st.v[0] == v || st.v[1] == v || st.v[2] == v;
        if has_u && has_v {
            return true; // this triangle collapses
        }
        let old_p = [positions[st.v[0]], positions[st.v[1]], positions[st.v[2]]];
        let old_c = old_p[1].sub(old_p[0]).cross(old_p[2].sub(old_p[0]));
        let old_len = old_c.length();
        if old_len <= 1e-14 {
            return true;
        }
        let old_n = old_c.scale(1.0 / old_len);

        let new_p = [
            if st.v[0] == u || st.v[0] == v { new_pos } else { old_p[0] },
            if st.v[1] == u || st.v[1] == v { new_pos } else { old_p[1] },
            if st.v[2] == u || st.v[2] == v { new_pos } else { old_p[2] },
        ];
        let new_c = new_p[1].sub(new_p[0]).cross(new_p[2].sub(new_p[0]));
        let new_len = new_c.length();
        if new_len <= 1e-12 {
            return false;
        }
        let new_n = new_c.scale(1.0 / new_len);
        old_n.dot(new_n) > min_normal_dot
    };

    for &ti in &v_tris[u] {
        if !check_tri(ti) {
            return None;
        }
    }
    for &ti in &v_tris[v] {
        if !check_tri(ti) {
            return None;
        }
    }

    Some(shared_tris)
}

fn rebuild_triangles(
    positions: &[Vec3],
    simp_tris: &[SimpTri],
    has_mats: bool,
    rep: &[(usize, usize)],
) -> (Vec<Triangle>, Vec<Option<usize>>, QemTrace) {
    let mut out_tris = Vec::with_capacity(simp_tris.len());
    let mut out_mats = if has_mats {
        Vec::with_capacity(simp_tris.len())
    } else {
        Vec::new()
    };
    let mut trace = QemTrace::default();

    for st in simp_tris {
        if !st.alive {
            continue;
        }
        let v = [positions[st.v[0]], positions[st.v[1]], positions[st.v[2]]];
        let cross = v[1].sub(v[0]).cross(v[2].sub(v[0]));
        let len = cross.length();
        if len <= 1e-13 {
            continue;
        }
        let n = cross.scale(1.0 / len);
        out_tris.push(Triangle {
            v,
            normal: n,
            v_normals: [n, n, n],
            color_idx: st.color_idx,
            vertex_colors: st.vertex_colors,
            uv: st.uv,
            texture_idx: st.texture_idx,
            chip_role: st.chip_role,
        });
        if has_mats {
            out_mats.push(st.material_idx);
        }
        trace.tri_origin.push(st.orig);
        trace.corner_origin.push([rep[st.v[0]], rep[st.v[1]], rep[st.v[2]]]);
    }

    (out_tris, out_mats, trace)
}

// ---------------------------------------------------------------------------
// Public `Part::reduce` and `Group::reduce` helpers
// ---------------------------------------------------------------------------

pub fn reduce_part(part: &Part, target_triangles: usize) -> Result<Part, String> {
    if target_triangles < MIN_REDUCE_TRIANGLES {
        return Err(format!(
            "triangles: cannot reduce closed shape below {MIN_REDUCE_TRIANGLES} triangles (got {target_triangles})"
        ));
    }
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let pm = part.build_mesh(label.to_string(), String::new());
    if pm.triangles.len() <= target_triangles {
        return Ok(part.clone());
    }

    let (baked_materials, orig_tri_mats) = if !pm.materials.is_empty() && !pm.tri_material.is_empty()
    {
        (pm.materials.clone(), pm.tri_material.clone())
    } else if !part.baked_materials.is_empty() && !part.baked_tri_materials.is_empty() {
        (part.baked_materials.clone(), part.baked_tri_materials.clone())
    } else {
        (Vec::new(), Vec::new())
    };

    let (mut out_tris, out_mats) =
        simplify_triangles_qem(&pm.triangles, &orig_tri_mats, target_triangles);
    if let Some(crease) = part.smooth_crease {
        compute_smooth_normals(&mut out_tris, crease);
    }

    Ok(Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: out_tris,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: part.smooth_crease.is_some(),
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials,
        baked_tri_materials: out_mats,
        from_copy_op: false,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: true,
        is_displaced: part.is_displaced,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: None,
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: crate::scene::PartGameMeta {
            source_id: crate::instancing::next_part_source_id(),
            library_tag: 0,
            collision: part.game.collision,
            shade: part.game.shade,
            morphs: Vec::new(),
            shape_post: None,
            texels: part.game.texels,
            follow_skin: None,
            apparel_over: None,
        },
    })
}

pub fn reduce_group(group: &Group, target_triangles: usize) -> Result<Group, String> {
    if target_triangles < MIN_REDUCE_TRIANGLES {
        return Err(format!(
            "triangles: cannot reduce shape below {MIN_REDUCE_TRIANGLES} triangles (got {target_triangles})"
        ));
    }
    let mut leaf_counts = Vec::new();
    collect_leaf_tri_counts(&group.children, &mut leaf_counts);
    let total_tris: usize = leaf_counts.iter().sum();
    if total_tris <= target_triangles {
        return Ok(group.clone());
    }
    let min_needed = leaf_counts.len() * MIN_REDUCE_TRIANGLES;
    if target_triangles < min_needed {
        return Err(format!(
            "triangles: group {:?} has {} parts requiring at least {} triangles (got {})",
            group.name,
            leaf_counts.len(),
            min_needed,
            target_triangles
        ));
    }

    // Allocate target triangles proportionally across leaf parts (at least 4 per part).
    let mut budgets = vec![MIN_REDUCE_TRIANGLES; leaf_counts.len()];
    let extra = target_triangles - min_needed;
    if extra > 0 && total_tris > 0 {
        let mut assigned = 0_usize;
        for (i, &c) in leaf_counts.iter().enumerate() {
            let share = ((extra as f64) * (c as f64) / (total_tris as f64)).floor() as usize;
            let capped = share.min(c.saturating_sub(MIN_REDUCE_TRIANGLES));
            budgets[i] += capped;
            assigned += capped;
        }
        let mut rem = extra.saturating_sub(assigned);
        for (i, &c) in leaf_counts.iter().enumerate() {
            if rem == 0 {
                break;
            }
            if budgets[i] < c {
                let add = (c - budgets[i]).min(rem);
                budgets[i] += add;
                rem -= add;
            }
        }
    }

    let mut cursor = 0_usize;
    let children = reduce_nodes(&group.children, &budgets, &mut cursor)?;
    Ok(Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    })
}

fn collect_leaf_tri_counts(nodes: &[SceneNode], out: &mut Vec<usize>) {
    for node in nodes {
        match node {
            SceneNode::Part(p) => out.push(p.triangle_count()),
            SceneNode::Group(g) => collect_leaf_tri_counts(&g.children, out),
            SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
        }
    }
}

fn reduce_nodes(
    nodes: &[SceneNode],
    budgets: &[usize],
    cursor: &mut usize,
) -> Result<Vec<SceneNode>, String> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                let b = budgets[*cursor];
                *cursor += 1;
                out.push(SceneNode::Part(reduce_part(p, b)?));
            }
            SceneNode::Group(g) => {
                out.push(SceneNode::Group(Group {
                    name: g.name.clone(),
                    children: reduce_nodes(&g.children, budgets, cursor)?,
                    joint: g.joint.clone(),
                    ridge_line: g.ridge_line,
                }));
            }
            SceneNode::Socket(s) => out.push(SceneNode::Socket(s.clone())),
            SceneNode::Skeleton(sk) => out.push(SceneNode::Skeleton(sk.clone())),
            SceneNode::Collider(c) => out.push(SceneNode::Collider(c.clone())),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Automatic far forms: `mw.asset(..., far="auto", far_budget=150)`
// ---------------------------------------------------------------------------

/// Build an automatic low-poly far `Asset` from the near `Asset` and its built `SceneMesh`:
/// leaves out `fine` and `mid` tagged parts, merges the rest, reduces each surviving component
/// proportionally to fit within `far_budget`, and preserves colours/materials.
pub fn generate_auto_far_asset(
    asset: &Asset,
    scene: &SceneMesh,
    far_budget: usize,
) -> Result<Asset, String> {
    let target_budget = far_budget.max(MIN_REDUCE_TRIANGLES);

    // 1. Keep only `Main` parts (leave out `Fine` and `Mid`). Fall back to all parts if none are `Main`.
    let main_indices: Vec<usize> = scene
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, pm)| pm.detail_tag == DetailTag::Main && !pm.triangles.is_empty())
        .map(|(i, _)| i)
        .collect();
    let keep_indices: Vec<usize> = if main_indices.is_empty() {
        scene
            .meshes
            .iter()
            .enumerate()
            .filter(|(_, pm)| !pm.triangles.is_empty())
            .map(|(i, _)| i)
            .collect()
    } else {
        main_indices
    };

    // 2. Determine whether we can preserve smooth normals and per-texel organic covers/stains
    //    directly on the far part(s) (baked styles Realistic/Painted add zero triangles for
    //    organic soft_covers & stains, preserving exact lichen and soil coloration at 60m both in
    //    the sheet `far` column and in the exported `_far.glb`).
    let is_baked_style = matches!(
        scene.style,
        crate::style::StyleKind::Realistic | crate::style::StyleKind::Painted
    );
    let all_covers_organic = keep_indices.iter().all(|&mi| {
        scene.meshes[mi]
            .soft_covers
            .iter()
            .all(|op| op.kind.is_organic())
    });

    // Group kept parts by identical (soft_covers, stains) when in baked styles so even multi-stone
    // assemblies (e.g. a cairn with stained base stone and lichen top stones) keep exact per-part
    // covers & stains on their far form without vertex-color aliasing or double-darkening in PBR.
    let mut cover_stain_buckets: Vec<(Vec<crate::cover::CoverOp>, Vec<crate::stain::StainOp>, Vec<usize>)> =
        Vec::new();
    let any_cover_or_stain = keep_indices.iter().any(|&mi| {
        !scene.meshes[mi].soft_covers.is_empty() || !scene.meshes[mi].stains.is_empty()
    });
    if is_baked_style && all_covers_organic && any_cover_or_stain {
        for &mi in &keep_indices {
            let pm = &scene.meshes[mi];
            if let Some(b) = cover_stain_buckets
                .iter_mut()
                .find(|(sc, st, _)| sc == &pm.soft_covers && st == &pm.stains)
            {
                b.2.push(mi);
            } else {
                cover_stain_buckets.push((pm.soft_covers.clone(), pm.stains.clone(), vec![mi]));
            }
        }
    }

    let any_merged_sets = keep_indices
        .iter()
        .any(|&mi| scene.meshes[mi].merged_covers.is_some());
    let use_direct_buckets = is_baked_style
        && !any_merged_sets
        && all_covers_organic
        && any_cover_or_stain
        && !cover_stain_buckets.is_empty()
        && cover_stain_buckets.len() <= 8
        && cover_stain_buckets.len() * MIN_REDUCE_TRIANGLES <= target_budget;

    if use_direct_buckets {
        // Compute surface area of each bucket to split `target_budget` proportionally.
        let bucket_areas: Vec<f64> = cover_stain_buckets
            .iter()
            .map(|(_, _, mis)| {
                let mut a = 0.0_f64;
                for &mi in mis {
                    for tri in &scene.meshes[mi].triangles {
                        a += 0.5 * tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])).length();
                    }
                }
                a.max(1e-6)
            })
            .collect();
        let total_b_area: f64 = bucket_areas.iter().sum::<f64>().max(1e-9);
        let min_all = cover_stain_buckets.len() * MIN_REDUCE_TRIANGLES;
        let extra = target_budget.saturating_sub(min_all);
        let mut bucket_budgets: Vec<usize> = bucket_areas
            .iter()
            .enumerate()
            .map(|(bi, &a)| {
                let orig_n: usize = cover_stain_buckets[bi]
                    .2
                    .iter()
                    .map(|&mi| scene.meshes[mi].triangles.len())
                    .sum();
                let share = ((extra as f64) * (a / total_b_area)).floor() as usize;
                (MIN_REDUCE_TRIANGLES + share).min(orig_n.max(MIN_REDUCE_TRIANGLES))
            })
            .collect();
        let used: usize = bucket_budgets.iter().sum();
        let mut rem = target_budget.saturating_sub(used);
        for (bi, (_, _, mis)) in cover_stain_buckets.iter().enumerate() {
            if rem == 0 {
                break;
            }
            let orig_n: usize = mis.iter().map(|&mi| scene.meshes[mi].triangles.len()).sum();
            if bucket_budgets[bi] < orig_n {
                let add = (orig_n - bucket_budgets[bi]).min(rem);
                bucket_budgets[bi] += add;
                rem -= add;
            }
        }

        let mut far_nodes: Vec<SceneNode> = Vec::with_capacity(cover_stain_buckets.len());
        for (bi, ((b_covers, b_stains, mis), b_budget)) in cover_stain_buckets
            .into_iter()
            .zip(bucket_budgets.into_iter())
            .enumerate()
        {
            let part_name = if bi == 0 {
                format!("{}_far_body", asset.name)
            } else {
                format!("{}_far_body_{bi}", asset.name)
            };
            let far_part = build_reduced_far_part(
                scene,
                &mis,
                b_budget,
                part_name,
                b_covers,
                b_stains,
                false,
            )?;
            far_nodes.push(SceneNode::Part(far_part));
        }

        let mut far_asset = Asset::new(
            format!("{}_far", asset.name),
            far_nodes,
            Some(target_budget),
            asset.palette.clone(),
        )?
        .with_style(asset.style);
        far_asset.painted = asset.painted.clone();
        far_asset.toon = asset.toon.clone();
        return Ok(far_asset);
    }

    let far_part = build_reduced_far_part(
        scene,
        &keep_indices,
        target_budget,
        format!("{}_far_body", asset.name),
        Vec::new(),
        Vec::new(),
        any_cover_or_stain,
    )?;

    let mut far_asset = Asset::new(
        format!("{}_far", asset.name),
        vec![SceneNode::Part(far_part)],
        Some(target_budget),
        asset.palette.clone(),
    )?
    .with_style(asset.style);
    far_asset.painted = asset.painted.clone();
    far_asset.toon = asset.toon.clone();

    Ok(far_asset)
}

/// Covers and stains of one part (or one merged cover set) for colouring a far form.
#[derive(Clone, Copy)]
struct CoverSource<'a> {
    bounds: crate::math::Aabb,
    soft_covers: &'a [crate::cover::CoverOp],
    stains: &'a [crate::stain::StainOp],
}

fn build_reduced_far_part(
    scene: &SceneMesh,
    keep_indices: &[usize],
    target_budget: usize,
    part_name: String,
    attach_covers: Vec<crate::cover::CoverOp>,
    attach_stains: Vec<crate::stain::StainOp>,
    bake_post_qem_vertex_colors: bool,
) -> Result<Part, String> {
    let mut merged_colors: Vec<Color> = Vec::new();
    let mut merged_palette: Vec<Color> = Vec::new();
    let mut merged_textures: Vec<TextureSpec> = Vec::new();
    let mut merged_materials: Vec<MaterialSpec> = Vec::new();
    let mut raw_tris: Vec<Triangle> = Vec::new();
    let mut raw_mats: Vec<Option<usize>> = Vec::new();
    let mut any_smooth = false;
    let mut max_crease_deg = 0.0_f64;

    for &mi in keep_indices {
        let pm = &scene.meshes[mi];
        if pm.is_smooth {
            any_smooth = true;
            max_crease_deg = max_crease_deg.max(pm.crease_deg);
        }
        let mut color_remap = Vec::with_capacity(pm.colors.len());
        for c in &pm.colors {
            color_remap.push(intern_color(&mut merged_colors, c));
        }
        for pc in &pm.palette_colors {
            intern_color(&mut merged_palette, pc);
        }
        let mut tex_remap = Vec::with_capacity(pm.textures.len());
        for tex in &pm.textures {
            let pos = match merged_textures.iter().position(|t| t == tex) {
                Some(i) => i,
                None => {
                    let i = merged_textures.len();
                    merged_textures.push(tex.clone());
                    i
                }
            };
            tex_remap.push(pos);
        }
        let mut mat_remap = Vec::with_capacity(pm.materials.len());
        for mat in &pm.materials {
            let pos = match merged_materials.iter().position(|m| m == mat) {
                Some(i) => i,
                None => {
                    let i = merged_materials.len();
                    merged_materials.push(mat.clone());
                    i
                }
            };
            mat_remap.push(pos);
        }

        for (ti_local, &(mut tri)) in pm.triangles.iter().enumerate() {
            let tri_mat = pm
                .triangle_material(ti_local)
                .and_then(|m| pm.materials.iter().position(|x| x == m))
                .map(|idx| mat_remap[idx]);

            tri.color_idx = color_remap[tri.color_idx];
            tri.texture_idx = tri.texture_idx.map(|ti| tex_remap[ti]);
            raw_tris.push(tri);
            raw_mats.push(tri_mat);
        }
    }

    if raw_tris.is_empty() {
        return Err(format!(
            "far: could not build automatic far form for {:?} (no geometry)",
            scene.asset_name
        ));
    }

    // 3. Split merged mesh into connected components, drop tiny sub-components if budget is very
    //    tight, and reduce each component proportionally to fit strictly within `target_budget`.
    let mut comps = extract_components_with_area(&raw_tris);
    comps.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0[0].cmp(&b.0[0])));

    let max_comps = (target_budget / MIN_REDUCE_TRIANGLES).max(1);
    if comps.len() > max_comps {
        comps.truncate(max_comps);
    }

    let total_orig: usize = comps.iter().map(|(c, _)| c.len()).sum();
    let total_area: f64 = comps.iter().map(|(_, a)| *a).sum::<f64>().max(1e-9);

    let mut final_tris: Vec<Triangle> = Vec::with_capacity(target_budget);
    let mut final_mats: Vec<Option<usize>> = Vec::with_capacity(target_budget);
    let has_any_mat = !merged_materials.is_empty();

    if total_orig <= target_budget {
        for (comp, _) in comps {
            for ti in comp {
                final_tris.push(raw_tris[ti]);
                if has_any_mat {
                    final_mats.push(raw_mats[ti]);
                }
            }
        }
    } else {
        let min_all = comps.len() * MIN_REDUCE_TRIANGLES;
        let extra = target_budget.saturating_sub(min_all);
        let mut comp_budgets: Vec<usize> = comps
            .iter()
            .map(|(c, area)| {
                let share = ((extra as f64) * (*area / total_area)).floor() as usize;
                (MIN_REDUCE_TRIANGLES + share).min(c.len())
            })
            .collect();
        let used: usize = comp_budgets.iter().sum();
        let mut rem = target_budget.saturating_sub(used);
        for (i, (c, _)) in comps.iter().enumerate() {
            if rem == 0 {
                break;
            }
            if comp_budgets[i] < c.len() {
                let add = (c.len() - comp_budgets[i]).min(rem);
                comp_budgets[i] += add;
                rem -= add;
            }
        }

        for ((comp, _), c_budget) in comps.into_iter().zip(comp_budgets.into_iter()) {
            let c_tris: Vec<Triangle> = comp.iter().map(|&ti| raw_tris[ti]).collect();
            let c_mats: Vec<Option<usize>> = if has_any_mat {
                comp.iter().map(|&ti| raw_mats[ti]).collect()
            } else {
                Vec::new()
            };
            let (rt, rm) = simplify_triangles_qem(&c_tris, &c_mats, c_budget);
            final_tris.extend(rt);
            if has_any_mat {
                final_mats.extend(rm);
            }
        }
    }

    // If topology guards prevented one component from reaching its exact share, run one final
    // global QEM pass on the combined mesh, and if tiny sub-components (such as small cover-shell
    // patches) still push over budget, drop the smallest trailing components until within budget.
    if final_tris.len() > target_budget {
        let (rt, rm) = simplify_triangles_qem(&final_tris, &final_mats, target_budget);
        final_tris = rt;
        final_mats = rm;
    }
    if final_tris.len() > target_budget {
        let mut rem_comps = extract_components_with_area(&final_tris);
        rem_comps.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0[0].cmp(&b.0[0])));
        let mut keep_tris = Vec::with_capacity(target_budget);
        let mut keep_mats = Vec::with_capacity(target_budget);
        for (ci, (comp, _)) in rem_comps.into_iter().enumerate() {
            if ci > 0 && keep_tris.len() + comp.len() > target_budget {
                continue;
            }
            for ti in comp {
                keep_tris.push(final_tris[ti]);
                if has_any_mat {
                    keep_mats.push(final_mats[ti]);
                }
            }
        }
        final_tris = keep_tris;
        final_mats = keep_mats;
        if final_tris.len() > target_budget {
            let (rt, rm) = simplify_triangles_qem(&final_tris, &final_mats, target_budget);
            final_tris = rt;
            final_mats = rm;
        }
    }

    let smooth_crease = if any_smooth {
        let crease = max_crease_deg.clamp(45.0, 65.0);
        compute_smooth_normals(&mut final_tris, crease);
        Some(crease)
    } else {
        None
    };

    // For non-baked styles (`flat`, `toon`, `neutral`) or non-organic plain covers, evaluate
    // area-averaged soft_covers & stains AFTER QEM so surviving vertices faithfully preserve
    // top/base colours at 60 m without exceeding `far_budget`.
    if bake_post_qem_vertex_colors {
        // One colour source per part, or per cover set of a merged part (slice 12c), each with
        // the bounds of the triangles it covers.
        let mut cover_parts: Vec<CoverSource<'_>> = Vec::new();
        for &mi in keep_indices {
            let pm = &scene.meshes[mi];
            if pm.soft_covers.is_empty() && pm.stains.is_empty() {
                continue;
            }
            match pm.merged_covers.as_ref().filter(|cs| cs.fits(pm.triangles.len())) {
                Some(cs) => {
                    // Bare sets stay sources too, so a merged box never borrows its rock's lichen.
                    for (k, set) in cs.sets.iter().enumerate() {
                        let pts: Vec<Vec3> = pm
                            .triangles
                            .iter()
                            .zip(cs.tri_set.iter())
                            .filter(|(_, &s)| s as usize == k)
                            .flat_map(|(t, _)| t.v)
                            .collect();
                        if !pts.is_empty() {
                            cover_parts.push(CoverSource {
                                bounds: crate::math::Aabb::from_points(&pts),
                                soft_covers: &set.covers,
                                stains: &set.stains,
                            });
                        }
                    }
                }
                None => cover_parts.push(CoverSource {
                    bounds: pm.bounds,
                    soft_covers: &pm.soft_covers,
                    stains: &pm.stains,
                }),
            }
        }
        if !cover_parts.is_empty() {
            for tri in &mut final_tris {
                if tri.vertex_colors.is_some() {
                    continue;
                }
                let base_c = merged_colors[tri.color_idx].to_linear_rgb();
                let center = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
                // Pick the source part whose AABB best contains/approaches this triangle center.
                let src_pm = cover_parts
                    .iter()
                    .copied()
                    .min_by(|a, b| {
                        let da = aabb_point_dist_sq(a.bounds, center);
                        let db = aabb_point_dist_sq(b.bounds, center);
                        da.total_cmp(&db)
                    })
                    .unwrap();
                let mut vc = [base_c; 3];
                for k in 0..3 {
                    let vn = if any_smooth {
                        tri.v_normals[k]
                    } else {
                        tri.normal
                    };
                    let p0 = tri.v[k];
                    let p1 = p0.add(tri.v[(k + 1) % 3]).scale(0.5);
                    let p2 = p0.add(tri.v[(k + 2) % 3]).scale(0.5);
                    let p3 = p0.scale(0.55).add(center.scale(0.45));
                    let pts = [p0, p1, p2, p3];
                    let mut acc = [0.0_f32; 3];
                    for &sp in &pts {
                        let mut c = base_c;
                        if !src_pm.soft_covers.is_empty() {
                            crate::cover::apply_soft_covers_to_linear_rgb(
                                &src_pm.soft_covers,
                                &src_pm.stains,
                                sp,
                                vn,
                                scene.tile,
                                &mut c,
                            );
                        }
                        if !src_pm.stains.is_empty() {
                            crate::stain::apply_stains_to_linear_rgb(
                                &src_pm.stains,
                                sp,
                                vn,
                                scene.tile,
                                &mut c,
                            );
                        }
                        acc[0] += c[0];
                        acc[1] += c[1];
                        acc[2] += c[2];
                    }
                    vc[k] = [acc[0] * 0.25, acc[1] * 0.25, acc[2] * 0.25];
                }
                tri.vertex_colors = Some(vc);
            }
        }
    }

    let primary_color = merged_colors[0].clone();
    let primary_tex = merged_textures.first().cloned();
    let primary_mat = if merged_materials.len() == 1
        && final_mats.iter().all(|m| *m == Some(0))
    {
        Some(merged_materials[0].clone())
    } else {
        None
    };

    Ok(Part {
        name: Some(part_name),
        kind: PartKind::Merged,
        primitive: Primitive::Baked {
            triangles: final_tris,
            colors: merged_colors,
            palette_colors: merged_palette,
            textures: merged_textures,
            has_baked_smooth: smooth_crease.is_some(),
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: primary_color,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: primary_tex,
        material: primary_mat,
        baked_materials: merged_materials,
        baked_tri_materials: if has_any_mat { final_mats } else { Vec::new() },
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease,
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: true,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: attach_covers,
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: attach_stains,
        auto_far_budget: None,
        game: crate::scene::PartGameMeta::fresh(),
    })
}

#[inline]
fn aabb_point_dist_sq(b: crate::math::Aabb, p: Vec3) -> f64 {
    let dx = if p.x < b.min.x {
        b.min.x - p.x
    } else if p.x > b.max.x {
        p.x - b.max.x
    } else {
        0.0
    };
    let dy = if p.y < b.min.y {
        b.min.y - p.y
    } else if p.y > b.max.y {
        p.y - b.max.y
    } else {
        0.0
    };
    let dz = if p.z < b.min.z {
        b.min.z - p.z
    } else if p.z > b.max.z {
        p.z - b.max.z
    } else {
        0.0
    };
    dx * dx + dy * dy + dz * dz
}

fn extract_components_with_area(tris: &[Triangle]) -> Vec<(Vec<usize>, f64)> {
    let n = tris.len();
    let mut vert_tris: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::with_capacity(n);
    for (ti, tri) in tris.iter().enumerate() {
        for &v in &tri.v {
            vert_tris.entry(quantize_pos(v)).or_default().push(ti);
        }
    }
    let mut visited = vec![false; n];
    let mut out = Vec::new();
    let mut queue = VecDeque::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push_back(start);
        let mut comp = Vec::new();
        let mut area = 0.0_f64;
        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            let t = &tris[cur];
            area += 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
            for &v in &t.v {
                if let Some(nbrs) = vert_tris.get(&quantize_pos(v)) {
                    for &nb in nbrs {
                        if !visited[nb] {
                            visited[nb] = true;
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }
        comp.sort_unstable();
        out.push((comp, area));
    }
    out
}

fn intern_color(colors: &mut Vec<Color>, c: &Color) -> usize {
    if let Some(pos) = colors.iter().position(|existing| existing == c) {
        pos
    } else {
        let idx = colors.len();
        colors.push(c.clone());
        idx
    }
}
