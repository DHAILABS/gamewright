use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::math::Vec3;
use crate::rock::quantize_pos;
use crate::scene::{PartMesh, Triangle};

/// Dihedral angle threshold above which an edge is always a chart seam (degrees).
pub const SHARP_SEAM_DEG: f64 = 38.0;
/// Maximum normal deviation from a chart's average normal during region growing (degrees).
const MAX_CONE_DEG: f64 = 52.0;
/// Charts flatter than this max normal deviation use exact isometric planar projection (degrees).
const PLANAR_LIMIT_DEG: f64 = 20.0;
/// Maximum allowed per-triangle stretch before a chart is recursively subdivided.
const MAX_CHART_STRETCH: f64 = 1.42;
/// Triangles whose three vertices all sit below this world Y (on a mesh that rises above ground)
/// are strictly underground and packed at tiny atlas density.
pub const BURIED_Y_THRESHOLD: f64 = -0.004;

#[inline]
pub fn is_triangle_buried(tri: &Triangle) -> bool {
    tri.v[0].y <= BURIED_Y_THRESHOLD
        && tri.v[1].y <= BURIED_Y_THRESHOLD
        && tri.v[2].y <= BURIED_Y_THRESHOLD
}

/// One flattened UV chart produced by the general unwrapper.
#[derive(Debug, Clone)]
pub struct UnwrappedChart {
    pub tri_indices: Vec<usize>,
    /// Flattened world-scale UVs (metres) parallel to `tri_indices`.
    pub tri_uvs: Vec<[[f64; 2]; 3]>,
    pub u_min: f64,
    pub v_min: f64,
    pub u_max: f64,
    pub v_max: f64,
    pub width_m: f64,
    pub height_m: f64,
    /// Worst area-weighted stretch inside this chart (`>= 1.0`).
    pub max_stretch: f64,
    /// True if flattened via LSCM rather than direct planar projection.
    pub used_lscm: bool,
    /// True if every triangle in this chart sits strictly underground (`y <= BURIED_Y_THRESHOLD`).
    pub is_buried: bool,
}

/// Complete general unwrap result for a triangle mesh.
#[derive(Debug, Clone)]
pub struct UnwrapResult {
    pub charts: Vec<UnwrappedChart>,
    /// Per-triangle world-scale flattened UVs indexed by original triangle index.
    pub tri_uvs: Vec<[[f64; 2]; 3]>,
    /// Chart index owning each triangle.
    pub tri_chart: Vec<usize>,
    /// Worst stretch across all charts.
    pub max_stretch: f64,
}

type VertKey = (i64, i64, i64);
type EdgeKey = (VertKey, VertKey);

#[inline]
fn edge_key(a: VertKey, b: VertKey) -> EdgeKey {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

#[derive(Clone, Copy)]
struct FrontierEntry {
    tri: usize,
    dihedral_deg: f64,
}

impl PartialEq for FrontierEntry {
    fn eq(&self, other: &Self) -> bool {
        self.tri == other.tri && self.dihedral_deg == other.dihedral_deg
    }
}
impl Eq for FrontierEntry {}

impl PartialOrd for FrontierEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FrontierEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by dihedral_deg, deterministic tie-break by tri index.
        other
            .dihedral_deg
            .total_cmp(&self.dihedral_deg)
            .then_with(|| other.tri.cmp(&self.tri))
    }
}

/// Unwrap an arbitrary `PartMesh` into non-overlapping, low-stretch, world-scale UV charts
/// using normal-guided region growing + planar/LSCM flattening.
pub fn unwrap_part_mesh(pm: &PartMesh) -> UnwrapResult {
    unwrap_triangles(&pm.triangles)
}

/// Unwrap a slice of triangles into non-overlapping, low-stretch, world-scale UV charts.
pub fn unwrap_triangles(tris: &[Triangle]) -> UnwrapResult {
    let n = tris.len();
    if n == 0 {
        return UnwrapResult {
            charts: Vec::new(),
            tri_uvs: Vec::new(),
            tri_chart: Vec::new(),
            max_stretch: 1.0,
        };
    }

    // 1. Build 3D edge adjacency and dihedral angles.
    let mut edge_to_tris: HashMap<EdgeKey, Vec<usize>> = HashMap::with_capacity(n * 2);
    let mut tri_areas = vec![0.0_f64; n];
    for (ti, tri) in tris.iter().enumerate() {
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        tri_areas[ti] = 0.5 * e1.cross(e2).length();
        for e in 0..3 {
            let a = quantize_pos(tri.v[e]);
            let b = quantize_pos(tri.v[(e + 1) % 3]);
            if a != b {
                edge_to_tris.entry(edge_key(a, b)).or_default().push(ti);
            }
        }
    }

    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for list in edge_to_tris.values() {
        if list.len() != 2 {
            continue;
        }
        let a = list[0];
        let b = list[1];
        let dot = tris[a].normal.dot(tris[b].normal).clamp(-1.0, 1.0);
        let deg = dot.acos().to_degrees();
        adj[a].push((b, deg));
        adj[b].push((a, deg));
    }
    for nbrs in &mut adj {
        nbrs.sort_by(|x, y| x.1.total_cmp(&y.1).then_with(|| x.0.cmp(&y.0)));
    }

    // Detect strictly buried underground triangles on meshes that rise above ground (e.g. sunk
    // boulders): keep buried triangles in separate compact charts so they never steal texture
    // space from the visible surface above y = 0.
    let has_above = tris
        .iter()
        .any(|t| t.v[0].y > 0.0 || t.v[1].y > 0.0 || t.v[2].y > 0.0);
    let tri_buried: Vec<bool> = if has_above {
        tris.iter().map(is_triangle_buried).collect()
    } else {
        vec![false; n]
    };

    // 2. Normal-cone region growing, preferring smallest dihedral angles so seams land on the
    //    sharpest edges. Seed largest-area triangles first.
    let mut seed_order: Vec<usize> = (0..n).collect();
    seed_order.sort_by(|&a, &b| tri_areas[b].total_cmp(&tri_areas[a]).then_with(|| a.cmp(&b)));

    let max_cone_cos = MAX_CONE_DEG.to_radians().cos();
    let buried_cone_cos = 82.0_f64.to_radians().cos();
    let mut assigned = vec![false; n];
    let mut raw_groups: Vec<(Vec<usize>, bool)> = Vec::new();
    let mut heap = BinaryHeap::new();

    for seed in seed_order {
        if assigned[seed] {
            continue;
        }
        let seed_buried = tri_buried[seed];
        let cone_cos = if seed_buried {
            buried_cone_cos
        } else {
            max_cone_cos
        };
        let seam_deg = if seed_buried { 85.0 } else { SHARP_SEAM_DEG };
        assigned[seed] = true;
        let mut group = vec![seed];
        let mut group_set: HashSet<usize> = HashSet::new();
        group_set.insert(seed);
        let mut avg_n = tris[seed].normal.scale(tri_areas[seed].max(1e-9));
        heap.clear();
        for &(nb, deg) in &adj[seed] {
            if !assigned[nb] && tri_buried[nb] == seed_buried && deg <= seam_deg {
                heap.push(FrontierEntry {
                    tri: nb,
                    dihedral_deg: deg,
                });
            }
        }

        while let Some(FrontierEntry { tri: cur, .. }) = heap.pop() {
            if assigned[cur] || tri_buried[cur] != seed_buried {
                continue;
            }
            let mean_n = avg_n.normalize();
            if tris[cur].normal.dot(mean_n) < cone_cos {
                continue;
            }
            // Never wrap around into a triangle that shares a sharp crease (> SHARP_SEAM_DEG)
            // with any triangle already in this chart, so sharp edges always remain seams.
            let crosses_sharp = adj[cur]
                .iter()
                .any(|&(nb, deg)| deg > seam_deg && group_set.contains(&nb));
            if crosses_sharp {
                continue;
            }
            assigned[cur] = true;
            group.push(cur);
            group_set.insert(cur);
            avg_n = avg_n.add(tris[cur].normal.scale(tri_areas[cur].max(1e-9)));

            for &(nb, deg) in &adj[cur] {
                if !assigned[nb] && tri_buried[nb] == seed_buried && deg <= seam_deg {
                    heap.push(FrontierEntry {
                        tri: nb,
                        dihedral_deg: deg,
                    });
                }
            }
        }
        group.sort_unstable();
        raw_groups.push((group, seed_buried));
    }

    // 3. Flatten each chart (planar when nearly flat, LSCM otherwise) with recursive splitting if
    //    any chart flips, self-overlaps, or exceeds `MAX_CHART_STRETCH`.
    let mut charts: Vec<UnwrappedChart> = Vec::new();
    for (group, is_buried) in raw_groups {
        flatten_and_collect(tris, group, 0, is_buried, &mut charts);
    }

    // Deterministic ordering of charts by first triangle index.
    charts.sort_by_key(|c| c.tri_indices.first().copied().unwrap_or(0));

    let mut tri_uvs = vec![[[0.0, 0.0]; 3]; n];
    let mut tri_chart = vec![0_usize; n];
    let mut worst_stretch = 1.0_f64;

    for (cid, chart) in charts.iter().enumerate() {
        if !chart.is_buried && chart.max_stretch > worst_stretch {
            worst_stretch = chart.max_stretch;
        }
        for (&ti, &uv) in chart.tri_indices.iter().zip(chart.tri_uvs.iter()) {
            tri_uvs[ti] = uv;
            tri_chart[ti] = cid;
        }
    }

    UnwrapResult {
        charts,
        tri_uvs,
        tri_chart,
        max_stretch: worst_stretch,
    }
}

fn flatten_and_collect(
    tris: &[Triangle],
    group: Vec<usize>,
    depth: usize,
    is_buried: bool,
    out: &mut Vec<UnwrappedChart>,
) {
    if group.is_empty() {
        return;
    }

    // Ensure connected components inside `group` are flattened independently.
    let components = split_connected_components(tris, &group);
    if components.len() > 1 {
        for comp in components {
            flatten_and_collect(tris, comp, depth, is_buried, out);
        }
        return;
    }

    // Compute area-weighted mean normal and max angular deviation.
    let mut n_sum = Vec3::ZERO;
    for &ti in &group {
        let t = &tris[ti];
        let a = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
        n_sum = n_sum.add(t.normal.scale(a.max(1e-9)));
    }
    let avg_n = if n_sum.length_sq() > 1e-18 {
        n_sum.normalize()
    } else {
        tris[group[0]].normal
    };

    let mut max_dev_deg = 0.0_f64;
    for &ti in &group {
        let d = tris[ti].normal.dot(avg_n).clamp(-1.0, 1.0).acos().to_degrees();
        if d > max_dev_deg {
            max_dev_deg = d;
        }
    }

    let attempt = if group.len() == 1 || max_dev_deg <= PLANAR_LIMIT_DEG {
        flatten_planar(tris, &group, avg_n).map(|uvs| (uvs, false))
    } else {
        flatten_lscm(tris, &group, avg_n)
            .map(|uvs| (uvs, true))
            .or_else(|| flatten_planar(tris, &group, avg_n).map(|uvs| (uvs, false)))
    };

    let stretch_limit = if is_buried { 4.5 } else { MAX_CHART_STRETCH };
    if let Some((uvs, used_lscm)) = attempt {
        let (valid, stretch) = evaluate_chart_uvs(tris, &group, &uvs);
        if valid && (stretch <= stretch_limit || group.len() <= 1 || depth >= 10) {
            out.push(build_unwrapped_chart(
                group, uvs, stretch, used_lscm, is_buried,
            ));
            return;
        }
    }

    if group.len() <= 1 {
        // Single triangle is always strictly isometric in its own plane.
        let ti = group[0];
        let uvs = vec![flatten_single_triangle(&tris[ti])];
        out.push(build_unwrapped_chart(group, uvs, 1.0, false, is_buried));
        return;
    }

    // Subdivide chart into two halves along its normal/spatial spread and recurse.
    let (left, right) = bisect_chart(tris, &group);
    if left.is_empty() || right.is_empty() {
        let mid = group.len() / 2;
        flatten_and_collect(tris, group[..mid].to_vec(), depth + 1, is_buried, out);
        flatten_and_collect(tris, group[mid..].to_vec(), depth + 1, is_buried, out);
    } else {
        flatten_and_collect(tris, left, depth + 1, is_buried, out);
        flatten_and_collect(tris, right, depth + 1, is_buried, out);
    }
}

fn split_connected_components(tris: &[Triangle], group: &[usize]) -> Vec<Vec<usize>> {
    if group.len() <= 1 {
        return vec![group.to_vec()];
    }
    let mut edge_map: HashMap<EdgeKey, Vec<usize>> = HashMap::with_capacity(group.len() * 2);
    for (local_i, &ti) in group.iter().enumerate() {
        let t = &tris[ti];
        for e in 0..3 {
            let a = quantize_pos(t.v[e]);
            let b = quantize_pos(t.v[(e + 1) % 3]);
            if a != b {
                edge_map.entry(edge_key(a, b)).or_default().push(local_i);
            }
        }
    }
    let mut visited = vec![false; group.len()];
    let mut comps = Vec::new();
    let mut queue = Vec::new();

    for start in 0..group.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push(start);
        let mut comp = Vec::new();
        let mut head = 0;
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            let ti = group[cur];
            comp.push(ti);
            let t = &tris[ti];
            for e in 0..3 {
                let a = quantize_pos(t.v[e]);
                let b = quantize_pos(t.v[(e + 1) % 3]);
                if a != b {
                    if let Some(nbrs) = edge_map.get(&edge_key(a, b)) {
                        for &nb in nbrs {
                            if !visited[nb] {
                                visited[nb] = true;
                                queue.push(nb);
                            }
                        }
                    }
                }
            }
        }
        comp.sort_unstable();
        comps.push(comp);
    }
    comps
}

#[inline]
fn chart_tangent_basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = up.cross(n).normalize();
    let v = n.cross(u).normalize();
    (u, v)
}

fn flatten_single_triangle(tri: &Triangle) -> [[f64; 2]; 3] {
    let e1 = tri.v[1].sub(tri.v[0]);
    let l1 = e1.length();
    if l1 <= 1e-12 {
        return [[0.0, 0.0], [1e-4, 0.0], [0.0, 1e-4]];
    }
    let ex = e1.scale(1.0 / l1);
    let n = tri.normal;
    let ey = n.cross(ex).normalize();
    let d2 = tri.v[2].sub(tri.v[0]);
    let x2 = d2.dot(ex);
    let y2 = d2.dot(ey);
    [[0.0, 0.0], [l1, 0.0], [x2, -y2]]
}

fn flatten_planar(tris: &[Triangle], group: &[usize], avg_n: Vec3) -> Option<Vec<[[f64; 2]; 3]>> {
    let (bu, bv) = chart_tangent_basis(avg_n);
    let mut uvs = Vec::with_capacity(group.len());
    for &ti in group {
        let t = &tris[ti];
        if t.normal.dot(avg_n) <= 0.15 {
            return None;
        }
        let mut tri_uv = [[0.0_f64; 2]; 3];
        for k in 0..3 {
            // Negate V to match glTF V-down convention (consistent with `uv.rs` box projection).
            tri_uv[k] = [t.v[k].dot(bu), -t.v[k].dot(bv)];
        }
        uvs.push(tri_uv);
    }
    Some(uvs)
}

/// Least-Squares Conformal Mapping (Lévy et al. 2002) solved via pure-Rust sparse Jacobi-PCG.
fn flatten_lscm(tris: &[Triangle], group: &[usize], avg_n: Vec3) -> Option<Vec<[[f64; 2]; 3]>> {
    // Weld local vertices inside this chart.
    let mut key_to_vid: HashMap<VertKey, usize> = HashMap::with_capacity(group.len() * 2);
    let mut vert_pos: Vec<Vec3> = Vec::new();
    let mut local_tris: Vec<[usize; 3]> = Vec::with_capacity(group.len());
    let mut edge_counts: HashMap<(usize, usize), usize> = HashMap::with_capacity(group.len() * 3);

    for &ti in group {
        let t = &tris[ti];
        let mut vids = [0_usize; 3];
        for k in 0..3 {
            let key = quantize_pos(t.v[k]);
            let vid = *key_to_vid.entry(key).or_insert_with(|| {
                let id = vert_pos.len();
                vert_pos.push(t.v[k]);
                id
            });
            vids[k] = vid;
        }
        if vids[0] == vids[1] || vids[1] == vids[2] || vids[2] == vids[0] {
            continue;
        }
        local_tris.push(vids);
        for e in 0..3 {
            let a = vids[e];
            let b = vids[(e + 1) % 3];
            let ek = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(ek).or_insert(0) += 1;
        }
    }

    let nv = vert_pos.len();
    if nv < 3 || local_tris.is_empty() {
        return None;
    }

    // Must be manifold with boundary (topological disk check: Euler characteristic V - E + F == 1).
    let ne = edge_counts.len();
    let nf = local_tris.len();
    if edge_counts.values().any(|&c| c > 2) {
        return None;
    }
    if (nv as isize) - (ne as isize) + (nf as isize) != 1 {
        return None;
    }

    let mut boundary_set: HashSet<usize> = HashSet::new();
    for (&(a, b), &c) in &edge_counts {
        if c == 1 {
            boundary_set.insert(a);
            boundary_set.insert(b);
        }
    }
    let mut boundary_verts: Vec<usize> = boundary_set.into_iter().collect();
    boundary_verts.sort_unstable();
    if boundary_verts.len() < 2 {
        return None;
    }

    // Choose the two farthest boundary vertices as conformal pins.
    let mut pin0 = boundary_verts[0];
    let mut pin1 = boundary_verts[1];
    let mut best_d2 = -1.0_f64;
    for i in 0..boundary_verts.len() {
        let va = boundary_verts[i];
        for &vb in &boundary_verts[(i + 1)..] {
            let d2 = vert_pos[va].sub(vert_pos[vb]).length_sq();
            if d2 > best_d2 {
                best_d2 = d2;
                pin0 = va;
                pin1 = vb;
            }
        }
    }
    if best_d2 <= 1e-12 {
        return None;
    }

    // Initial planar coordinates for pin placement and PCG warm start.
    let (bu, bv) = chart_tangent_basis(avg_n);
    let init_uv: Vec<[f64; 2]> = vert_pos
        .iter()
        .map(|p| [p.dot(bu), p.dot(bv)])
        .collect();

    let mut pin_uv0 = init_uv[pin0];
    let mut pin_uv1 = init_uv[pin1];
    let pin_2d_d2 = (pin_uv1[0] - pin_uv0[0]).powi(2) + (pin_uv1[1] - pin_uv0[1]).powi(2);
    if pin_2d_d2 < 1e-8 {
        pin_uv0 = [0.0, 0.0];
        pin_uv1 = [best_d2.sqrt(), 0.0];
    }

    // Map free vertices to solver indices 0..(nv - 2).
    let mut free_idx = vec![usize::MAX; nv];
    let mut n_free = 0_usize;
    for v in 0..nv {
        if v != pin0 && v != pin1 {
            free_idx[v] = n_free;
            n_free += 1;
        }
    }
    let n_vars = n_free * 2;

    // Assemble symmetric positive definite normal equations M = A^T A, rhs = A^T b.
    let mut rows: Vec<HashMap<usize, f64>> = vec![HashMap::new(); n_vars];
    let mut rhs = vec![0.0_f64; n_vars];

    for &[i0, i1, i2] in &local_tris {
        let p0 = vert_pos[i0];
        let p1 = vert_pos[i1];
        let p2 = vert_pos[i2];
        let e1 = p1.sub(p0);
        let e2 = p2.sub(p0);
        let l1 = e1.length();
        if l1 <= 1e-12 {
            continue;
        }
        let ex = e1.scale(1.0 / l1);
        let n_tri = e1.cross(e2);
        let area2 = n_tri.length();
        if area2 <= 1e-14 {
            continue;
        }
        let n_unit = n_tri.scale(1.0 / area2);
        let ey = n_unit.cross(ex);

        let x0 = 0.0_f64;
        let y0 = 0.0_f64;
        let x1 = l1;
        let y1 = 0.0_f64;
        let x2 = e2.dot(ex);
        let y2 = e2.dot(ey);

        let inv_s = 1.0 / area2.sqrt();
        let a = [(y1 - y2) * inv_s, (y2 - y0) * inv_s, (y0 - y1) * inv_s];
        let b = [(x2 - x1) * inv_s, (x0 - x2) * inv_s, (x1 - x0) * inv_s];
        let vids = [i0, i1, i2];

        // Two Cauchy-Riemann residual rows per triangle:
        // Row 0: sum(a_m * u_m - b_m * v_m) = 0
        // Row 1: sum(b_m * u_m + a_m * v_m) = 0
        for eq in 0..2 {
            let mut terms: [(usize, f64); 6] = [(0, 0.0); 6];
            let mut n_terms = 0_usize;
            let mut const_val = 0.0_f64;

            for m in 0..3 {
                let (cu, cv) = if eq == 0 {
                    (a[m], -b[m])
                } else {
                    (b[m], a[m])
                };
                let vid = vids[m];
                if vid == pin0 {
                    const_val += cu * pin_uv0[0] + cv * pin_uv0[1];
                } else if vid == pin1 {
                    const_val += cu * pin_uv1[0] + cv * pin_uv1[1];
                } else {
                    let fi = free_idx[vid];
                    if cu.abs() > 0.0 {
                        terms[n_terms] = (fi * 2, cu);
                        n_terms += 1;
                    }
                    if cv.abs() > 0.0 {
                        terms[n_terms] = (fi * 2 + 1, cv);
                        n_terms += 1;
                    }
                }
            }

            for p in 0..n_terms {
                let (rp, cp) = terms[p];
                rhs[rp] -= cp * const_val;
                for q in 0..n_terms {
                    let (rq, cq) = terms[q];
                    *rows[rp].entry(rq).or_insert(0.0) += cp * cq;
                }
            }
        }
    }

    // Convert to sorted CSR rows for deterministic, cache-friendly SpMV.
    let mut mat: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n_vars);
    let mut inv_diag = vec![1.0_f64; n_vars];
    for (r_idx, mut map) in rows.into_iter().enumerate() {
        let diag = map.entry(r_idx).or_insert(0.0);
        *diag += 1e-12;
        inv_diag[r_idx] = 1.0 / (*diag).max(1e-12);
        let mut row: Vec<(usize, f64)> = map.into_iter().collect();
        row.sort_unstable_by_key(|&(col, _)| col);
        mat.push(row);
    }

    // Warm-start x from planar projection and solve with Jacobi-PCG.
    let mut x = vec![0.0_f64; n_vars];
    for v in 0..nv {
        let fi = free_idx[v];
        if fi != usize::MAX {
            x[fi * 2] = init_uv[v][0];
            x[fi * 2 + 1] = init_uv[v][1];
        }
    }
    if n_vars > 0 && !solve_pcg(&mat, &inv_diag, &rhs, &mut x) {
        return None;
    }

    // Gather final vertex UVs.
    let mut solved_uv = vec![[0.0_f64; 2]; nv];
    solved_uv[pin0] = pin_uv0;
    solved_uv[pin1] = pin_uv1;
    for v in 0..nv {
        let fi = free_idx[v];
        if fi != usize::MAX {
            solved_uv[v] = [x[fi * 2], x[fi * 2 + 1]];
        }
    }

    // Rescale chart to exact world-scale surface area (metres) and orient to V-down glTF space.
    let mut area_3d = 0.0_f64;
    let mut signed_area_2d = 0.0_f64;
    for (&ti, &[i0, i1, i2]) in group.iter().zip(local_tris.iter()) {
        let t = &tris[ti];
        area_3d += 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
        let u0 = solved_uv[i0];
        let u1 = solved_uv[i1];
        let u2 = solved_uv[i2];
        signed_area_2d += 0.5 * ((u1[0] - u0[0]) * (u2[1] - u0[1]) - (u1[1] - u0[1]) * (u2[0] - u0[0]));
    }
    if signed_area_2d.abs() <= 1e-14 || !signed_area_2d.is_finite() {
        return None;
    }
    let flip_v = if signed_area_2d < 0.0 { 1.0 } else { -1.0 };
    let scale = (area_3d / signed_area_2d.abs()).sqrt();
    if !scale.is_finite() || scale <= 1e-6 {
        return None;
    }

    let mut out_uvs = Vec::with_capacity(group.len());
    for &ti in group {
        let t = &tris[ti];
        let mut tri_uv = [[0.0_f64; 2]; 3];
        for k in 0..3 {
            let vid = key_to_vid[&quantize_pos(t.v[k])];
            tri_uv[k] = [solved_uv[vid][0] * scale, solved_uv[vid][1] * scale * flip_v];
        }
        out_uvs.push(tri_uv);
    }

    Some(out_uvs)
}

/// Sparse symmetric positive definite Jacobi-Preconditioned Conjugate Gradient solver.
fn solve_pcg(
    mat: &[Vec<(usize, f64)>],
    inv_diag: &[f64],
    rhs: &[f64],
    x: &mut [f64],
) -> bool {
    let n = rhs.len();
    let mut r = vec![0.0_f64; n];
    let mut z = vec![0.0_f64; n];
    let mut p = vec![0.0_f64; n];
    let mut ap = vec![0.0_f64; n];

    // r = rhs - A * x
    spmv(mat, x, &mut ap);
    let mut rhs_norm2 = 0.0_f64;
    let mut r_norm2 = 0.0_f64;
    for i in 0..n {
        r[i] = rhs[i] - ap[i];
        z[i] = inv_diag[i] * r[i];
        p[i] = z[i];
        rhs_norm2 += rhs[i] * rhs[i];
        r_norm2 += r[i] * r[i];
    }

    let tol2 = 1e-18 * (rhs_norm2 + 1.0);
    if r_norm2 <= tol2 {
        return true;
    }

    let mut rz = dot(n, &r, &z);
    let max_iters = (n * 4).clamp(64, 1200);

    for _ in 0..max_iters {
        spmv(mat, &p, &mut ap);
        let pap = dot(n, &p, &ap);
        if !pap.is_finite() || pap <= 1e-24 {
            break;
        }
        let alpha = rz / pap;
        let mut next_r_norm2 = 0.0_f64;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            next_r_norm2 += r[i] * r[i];
        }
        if !next_r_norm2.is_finite() {
            return false;
        }
        if next_r_norm2 <= tol2 {
            return true;
        }
        for i in 0..n {
            z[i] = inv_diag[i] * r[i];
        }
        let next_rz = dot(n, &r, &z);
        if rz.abs() <= 1e-30 {
            break;
        }
        let beta = next_rz / rz;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
        rz = next_rz;
    }

    x.iter().all(|v| v.is_finite())
}

#[inline]
fn spmv(mat: &[Vec<(usize, f64)>], x: &[f64], out: &mut [f64]) {
    for (i, row) in mat.iter().enumerate() {
        let mut s = 0.0_f64;
        for &(col, val) in row {
            s += val * x[col];
        }
        out[i] = s;
    }
}

#[inline]
fn dot(n: usize, a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.0_f64;
    for i in 0..n {
        s += a[i] * b[i];
    }
    s
}

/// Evaluate chart UV validity (consistent non-zero triangle winding, no self-overlap) and worst
/// Jacobian stretch/anisotropy ratio (`>= 1.0`).
fn evaluate_chart_uvs(
    tris: &[Triangle],
    group: &[usize],
    uvs: &[[[f64; 2]; 3]],
) -> (bool, f64) {
    let mut ref_sign = 0.0_f64;
    let mut u_min = f64::INFINITY;
    let mut v_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut sum_uv_area = 0.0_f64;
    let mut max_stretch = 1.0_f64;

    for (&ti, &uv) in group.iter().zip(uvs.iter()) {
        let t = &tris[ti];
        let dp1 = t.v[1].sub(t.v[0]);
        let dp2 = t.v[2].sub(t.v[0]);
        let world_area = 0.5 * dp1.cross(dp2).length();
        if world_area <= 1e-10 {
            continue;
        }
        for c in uv {
            if !c[0].is_finite() || !c[1].is_finite() {
                return (false, f64::INFINITY);
            }
            u_min = u_min.min(c[0]);
            v_min = v_min.min(c[1]);
            u_max = u_max.max(c[0]);
            v_max = v_max.max(c[1]);
        }

        let du1 = uv[1][0] - uv[0][0];
        let dv1 = uv[1][1] - uv[0][1];
        let du2 = uv[2][0] - uv[0][0];
        let dv2 = uv[2][1] - uv[0][1];
        let det = du1 * dv2 - dv1 * du2;
        if det.abs() <= 1e-12 {
            return (false, f64::INFINITY);
        }
        if ref_sign == 0.0 {
            ref_sign = det.signum();
        } else if det * ref_sign < 0.0 {
            // Flipped / folded triangle inside chart.
            return (false, f64::INFINITY);
        }
        sum_uv_area += 0.5 * det.abs();

        let inv_det = 1.0 / det;
        let dp_du = dp1.scale(dv2 * inv_det).sub(dp2.scale(dv1 * inv_det));
        let dp_dv = dp2.scale(du1 * inv_det).sub(dp1.scale(du2 * inv_det));
        let a = dp_du.length_sq();
        let b = dp_du.dot(dp_dv);
        let c = dp_dv.length_sq();
        let trace = a + c;
        let disc = ((a - c) * (a - c) + 4.0 * b * b).sqrt();
        let lam_max = (0.5 * (trace + disc)).max(1e-12);
        let lam_min = (0.5 * (trace - disc)).max(1e-12);
        let s_max = lam_max.sqrt();
        let s_min = lam_min.sqrt();
        let aniso = s_max / s_min;
        let scale_dev = s_max.max(1.0 / s_min.max(1e-6));
        let stretch = aniso.max(scale_dev);
        if stretch > max_stretch {
            max_stretch = stretch;
        }
    }

    let bbox_area = ((u_max - u_min) * (v_max - v_min)).max(1e-12);
    if group.len() > 2 && sum_uv_area > bbox_area * 1.08 {
        // Overlapping folded triangles inside the chart's bounding box.
        return (false, max_stretch);
    }

    (true, max_stretch)
}

/// Split a chart into two halves along its normal variance (2-means on triangle normals, falling
/// back to spatial bisection along longest axis if normals are nearly parallel).
fn bisect_chart(tris: &[Triangle], group: &[usize]) -> (Vec<usize>, Vec<usize>) {
    // Pick the pair of triangles with the most opposing normals (or farthest centroids).
    let mut seed_a = group[0];
    let mut seed_b = group[group.len() - 1];
    let mut min_dot = 1.0_f64;
    let step = (group.len() / 24).max(1);
    let sampled: Vec<usize> = group.iter().copied().step_by(step).collect();
    for i in 0..sampled.len() {
        let ta = sampled[i];
        for &tb in &sampled[(i + 1)..] {
            let d = tris[ta].normal.dot(tris[tb].normal);
            if d < min_dot {
                min_dot = d;
                seed_a = ta;
                seed_b = tb;
            }
        }
    }

    let mut left = Vec::new();
    let mut right = Vec::new();

    if min_dot < 0.96 {
        let mut na = tris[seed_a].normal;
        let mut nb = tris[seed_b].normal;
        for _ in 0..3 {
            left.clear();
            right.clear();
            let mut sum_a = Vec3::ZERO;
            let mut sum_b = Vec3::ZERO;
            for &ti in group {
                let n = tris[ti].normal;
                if n.dot(na) >= n.dot(nb) {
                    left.push(ti);
                    sum_a = sum_a.add(n);
                } else {
                    right.push(ti);
                    sum_b = sum_b.add(n);
                }
            }
            if sum_a.length_sq() > 1e-12 {
                na = sum_a.normalize();
            }
            if sum_b.length_sq() > 1e-12 {
                nb = sum_b.normalize();
            }
        }
    } else {
        // Spatial split along longest centroid extent.
        let mut cmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut cmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut cents = Vec::with_capacity(group.len());
        for &ti in group {
            let t = &tris[ti];
            let c = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
            cmin.x = cmin.x.min(c.x);
            cmin.y = cmin.y.min(c.y);
            cmin.z = cmin.z.min(c.z);
            cmax.x = cmax.x.max(c.x);
            cmax.y = cmax.y.max(c.y);
            cmax.z = cmax.z.max(c.z);
            cents.push((ti, c));
        }
        let ext = cmax.sub(cmin);
        let mid_x = 0.5 * (cmin.x + cmax.x);
        let mid_y = 0.5 * (cmin.y + cmax.y);
        let mid_z = 0.5 * (cmin.z + cmax.z);
        for (ti, c) in cents {
            let go_left = if ext.x >= ext.y && ext.x >= ext.z {
                c.x <= mid_x
            } else if ext.y >= ext.z {
                c.y <= mid_y
            } else {
                c.z <= mid_z
            };
            if go_left {
                left.push(ti);
            } else {
                right.push(ti);
            }
        }
    }

    (left, right)
}

fn build_unwrapped_chart(
    tri_indices: Vec<usize>,
    tri_uvs: Vec<[[f64; 2]; 3]>,
    max_stretch: f64,
    used_lscm: bool,
    is_buried: bool,
) -> UnwrappedChart {
    let mut u_min = f64::INFINITY;
    let mut v_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for uv in &tri_uvs {
        for c in uv {
            u_min = u_min.min(c[0]);
            v_min = v_min.min(c[1]);
            u_max = u_max.max(c[0]);
            v_max = v_max.max(c[1]);
        }
    }
    let width_m = (u_max - u_min).max(1e-3);
    let height_m = (v_max - v_min).max(1e-3);
    UnwrappedChart {
        tri_indices,
        tri_uvs,
        u_min,
        v_min,
        u_max: u_min + width_m,
        v_max: v_min + height_m,
        width_m,
        height_m,
        max_stretch,
        used_lscm,
        is_buried,
    }
}
