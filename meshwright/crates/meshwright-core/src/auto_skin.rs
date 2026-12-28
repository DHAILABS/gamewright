//! Slice 33: automatic skinning (`part.skin(rig)`, `rig.bind(...)`).
//!
//! Weights in the manner of Blender's bone heat:
//! - each vertex finds the nearest bone it can *see* (the segment from the vertex to the bone does
//!   not pass through the part's own surface), so an arm close to the ribs does not take the ribs;
//! - that bone heats the vertex with strength `1 / d²` (d: distance to the bone);
//! - heat diffuses over the mesh's own connectivity (`(L + H) w = H p`, solved per bone with a
//!   preconditioned conjugate gradient), so weights blend smoothly across joints and never cross a
//!   gap in the mesh;
//! - a connected piece whose weight sits at least `RIGID_SHARE` on one bone (a helmet, a boot, an
//!   eye) is put wholly on that bone;
//! - at most four weights per vertex, weights under `MIN_WEIGHT` dropped, normalised exactly in
//!   f32, ties broken by bone index: deterministic.

use std::collections::HashMap;

use crate::math::{clean_zero_f32, Vec3};
use crate::rig::Skeleton;
use crate::scene::{PartMesh, Triangle};

/// A connected piece with at least this share of its weight on one bone goes rigidly on that bone.
pub const RIGID_SHARE: f64 = 0.85;
/// How much further a point past a continued bone's tail counts from that bone when choosing
/// its nearest bone (so the child wins near the joint).
pub const PAST_TAIL: f64 = 1.5;
/// How much further a point behind a child bone's head counts from that bone when choosing its
/// nearest bone (so a thigh does not steal the waist above the hip, while remaining below
/// `PAST_TAIL` so a heel below the ankle still goes with the foot).
pub const PAST_HEAD: f64 = 1.45;
/// Maximum ratio to the closest bone's distance at which a visible bone may be picked as a
/// vertex's direct heat source; prevents a tight crease (e.g. between toes) from picking an
/// unrelated bone metres away through open air.
const VIS_MAX_RATIO: f64 = 3.0;
/// Dimensionless stiffness `c` in `(L + c/d^2) w = (c/d^2) p`. Since `L` uses `1/l^2` edge
/// weights (~`-1.5 nabla^2` on a triangulated quad mesh), `c = 2.0` keeps joint blends smooth
/// (`lambda ~ 0.87 * d`) while the smooth far-field sink stops heat from bleeding across the body.
pub const HEAT_STIFFNESS: f64 = 2.0;
/// Distance (as a multiple of both the bone's own skin radius and the vertex's distance to its
/// nearest bone) where the smooth far-field sink starts damping a bone's diffused heat toward 0.
pub const REACH_MULT: f64 = 1.8;
/// Outer cutoff (as a multiple of radius / nearest distance) where a bone's weight is already
/// negligible and vertices are excluded from that bone's CG solve.
const PRUNE_MULT: f64 = 3.5;
/// Weights below this are faded out before normalising.
pub const MIN_WEIGHT: f64 = 0.02;
const WELD_SCALE: f64 = 1e5;
const CG_MAX_ITERS: usize = 600;
const CG_TOL: f64 = 1e-7;

/// Welded vertices of a triangle soup: unique positions and each corner's vertex id.
pub struct Welded {
    pub verts: Vec<Vec3>,
    pub corner: Vec<[usize; 3]>,
}

pub fn weld(triangles: &[Triangle]) -> Welded {
    let mut map: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut verts = Vec::new();
    let mut corner = Vec::with_capacity(triangles.len());
    for t in triangles {
        let mut c = [0usize; 3];
        for k in 0..3 {
            let p = t.v[k];
            let key = (
                (p.x * WELD_SCALE).round() as i64,
                (p.y * WELD_SCALE).round() as i64,
                (p.z * WELD_SCALE).round() as i64,
            );
            let id = *map.entry(key).or_insert_with(|| {
                verts.push(p);
                verts.len() - 1
            });
            c[k] = id;
        }
        corner.push(c);
    }
    Welded { verts, corner }
}

/// Unique undirected edges of the welded mesh, sorted.
pub fn edges(w: &Welded) -> Vec<(usize, usize)> {
    let mut e: Vec<(usize, usize)> = Vec::with_capacity(w.corner.len() * 3);
    for c in &w.corner {
        for k in 0..3 {
            let (a, b) = (c[k], c[(k + 1) % 3]);
            if a != b {
                e.push((a.min(b), a.max(b)));
            }
        }
    }
    e.sort_unstable();
    e.dedup();
    e
}

/// Connected components (union-find), as a component id per vertex numbered in first-seen order.
pub fn components(n: usize, edges: &[(usize, usize)]) -> (Vec<usize>, usize) {
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for &(a, b) in edges {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            parent[hi] = lo;
        }
    }
    let mut ids = vec![usize::MAX; n];
    let mut remap: HashMap<usize, usize> = HashMap::new();
    let mut count = 0;
    for v in 0..n {
        let r = find(&mut parent, v);
        let id = *remap.entry(r).or_insert_with(|| {
            count += 1;
            count - 1
        });
        ids[v] = id;
    }
    (ids, count)
}

/// Distance from `p` to the segment `a`-`b`, and the closest point.
pub fn segment_closest(p: Vec3, a: Vec3, b: Vec3) -> (f64, Vec3) {
    let d = b.sub(a);
    let l2 = d.length_sq();
    let u = if l2 > 1e-18 { (p.sub(a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let c = a.add(d.scale(u));
    (p.sub(c).length(), c)
}

/// A uniform grid over triangles for segment-occlusion queries, stored in flat CSR layout
/// and traversed with exact 3D Amanatides–Woo DDA.
pub struct TriGrid<'a> {
    tris: &'a [[Vec3; 3]],
    min: Vec3,
    max: Vec3,
    cell: f64,
    inv_cell: f64,
    dims: [usize; 3],
    cell_offsets: Vec<u32>,
    cell_tris: Vec<u32>,
}

impl<'a> TriGrid<'a> {
    pub fn new(tris: &'a [[Vec3; 3]]) -> Self {
        let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for t in tris {
            for p in t {
                min = Vec3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
                max = Vec3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
            }
        }
        if tris.is_empty() {
            min = Vec3::ZERO;
            max = Vec3::ZERO;
        }
        let size = max.sub(min);
        let longest = size.x.max(size.y).max(size.z).max(1e-6);
        // About 48 cells along the longest side, but never finer than 5 mm.
        let cell = (longest / 48.0).max(0.005);
        let inv_cell = 1.0 / cell;
        let dims = [
            ((size.x * inv_cell).floor() as usize + 1).min(256),
            ((size.y * inv_cell).floor() as usize + 1).min(256),
            ((size.z * inv_cell).floor() as usize + 1).min(256),
        ];
        let grid_max = Vec3::new(
            min.x + dims[0] as f64 * cell,
            min.y + dims[1] as f64 * cell,
            min.z + dims[2] as f64 * cell,
        );
        let n_cells = dims[0] * dims[1] * dims[2];
        let mut g = TriGrid {
            tris,
            min,
            max: grid_max,
            cell,
            inv_cell,
            dims,
            cell_offsets: Vec::new(),
            cell_tris: Vec::new(),
        };
        // Pad each triangle's AABB slightly so rays grazing a cell face or hitting within
        // `ray_triangle_hit`'s 1e-7 barycentric tolerance cannot miss a boundary triangle.
        const PAD: f64 = 1e-6;
        let mut counts = vec![0u32; n_cells];
        let mut tri_ranges: Vec<([u16; 3], [u16; 3])> = Vec::with_capacity(tris.len());
        let d1 = dims[1];
        let d2 = dims[2];
        for t in tris {
            let lo = g.cell_of(Vec3::new(
                t[0].x.min(t[1].x).min(t[2].x) - PAD,
                t[0].y.min(t[1].y).min(t[2].y) - PAD,
                t[0].z.min(t[1].z).min(t[2].z) - PAD,
            ));
            let hi = g.cell_of(Vec3::new(
                t[0].x.max(t[1].x).max(t[2].x) + PAD,
                t[0].y.max(t[1].y).max(t[2].y) + PAD,
                t[0].z.max(t[1].z).max(t[2].z) + PAD,
            ));
            tri_ranges.push((
                [lo[0] as u16, lo[1] as u16, lo[2] as u16],
                [hi[0] as u16, hi[1] as u16, hi[2] as u16],
            ));
            for x in lo[0]..=hi[0] {
                let xb = x * d1;
                for y in lo[1]..=hi[1] {
                    let yb = (xb + y) * d2;
                    for z in lo[2]..=hi[2] {
                        counts[yb + z] += 1;
                    }
                }
            }
        }
        let mut cell_offsets = Vec::with_capacity(n_cells + 1);
        let mut total = 0u32;
        for &c in &counts {
            cell_offsets.push(total);
            total += c;
        }
        cell_offsets.push(total);
        let mut cell_tris = vec![0u32; total as usize];
        let mut cursor = cell_offsets[..n_cells].to_vec();
        for (ti, &(lo, hi)) in tri_ranges.iter().enumerate() {
            let ti = ti as u32;
            for x in (lo[0] as usize)..=(hi[0] as usize) {
                let xb = x * d1;
                for y in (lo[1] as usize)..=(hi[1] as usize) {
                    let yb = (xb + y) * d2;
                    for z in (lo[2] as usize)..=(hi[2] as usize) {
                        let pos = cursor[yb + z] as usize;
                        cell_tris[pos] = ti;
                        cursor[yb + z] = (pos + 1) as u32;
                    }
                }
            }
        }
        g.cell_offsets = cell_offsets;
        g.cell_tris = cell_tris;
        g
    }

    #[inline]
    fn cell_of(&self, p: Vec3) -> [usize; 3] {
        let f = |v: f64, m: f64, n: usize| -> usize {
            let i = ((v - m) * self.inv_cell).floor();
            if i <= 0.0 {
                0
            } else {
                (i as usize).min(n - 1)
            }
        };
        [
            f(p.x, self.min.x, self.dims[0]),
            f(p.y, self.min.y, self.dims[1]),
            f(p.z, self.min.z, self.dims[2]),
        ]
    }

    #[inline]
    fn segment_blocked_with<F: Fn(usize) -> bool>(
        &self,
        a: Vec3,
        b: Vec3,
        skip_slice: &[u32],
        skip_fn: F,
        stamp: &mut [u32],
        tick: &mut u32,
    ) -> bool {
        let d = b.sub(a);
        if d.length_sq() < 1e-18 || self.tris.is_empty() {
            return false;
        }
        // Clip segment parameter t in [0, 1] against grid bounds (expanded by 1e-6).
        let mut t_enter = 0.0_f64;
        let mut t_exit = 1.0_f64;
        const SLAB_PAD: f64 = 1e-6;
        let axes = [
            (a.x, d.x, self.min.x - SLAB_PAD, self.max.x + SLAB_PAD),
            (a.y, d.y, self.min.y - SLAB_PAD, self.max.y + SLAB_PAD),
            (a.z, d.z, self.min.z - SLAB_PAD, self.max.z + SLAB_PAD),
        ];
        for &(ao, dd, lo, hi) in &axes {
            if dd.abs() < 1e-18 {
                if ao < lo || ao > hi {
                    return false;
                }
            } else {
                let inv = 1.0 / dd;
                let mut t0 = (lo - ao) * inv;
                let mut t1 = (hi - ao) * inv;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                if t0 > t_enter {
                    t_enter = t0;
                }
                if t1 < t_exit {
                    t_exit = t1;
                }
                if t_enter > t_exit {
                    return false;
                }
            }
        }
        if t_exit <= 1e-6 || t_enter >= 1.0 - 1e-6 {
            return false;
        }

        *tick = tick.wrapping_add(1);
        if *tick == 0 {
            stamp.fill(0);
            *tick = 1;
        }
        let cur_tick = *tick;
        for &ti in skip_slice {
            if (ti as usize) < stamp.len() {
                stamp[ti as usize] = cur_tick;
            }
        }

        let p_start = a.add(d.scale(t_enter));
        let start = self.cell_of(p_start);
        let mut cx = start[0] as isize;
        let mut cy = start[1] as isize;
        let mut cz = start[2] as isize;
        let d0 = self.dims[0] as isize;
        let d1 = self.dims[1] as isize;
        let d2 = self.dims[2] as isize;
        let d1u = self.dims[1];
        let d2u = self.dims[2];

        let (step_x, mut t_max_x, t_delta_x) = if d.x > 1e-18 {
            let next = self.min.x + (cx + 1) as f64 * self.cell;
            (1isize, (next - a.x) / d.x, self.cell / d.x)
        } else if d.x < -1e-18 {
            let next = self.min.x + cx as f64 * self.cell;
            (-1isize, (next - a.x) / d.x, -self.cell / d.x)
        } else {
            (0isize, f64::INFINITY, f64::INFINITY)
        };
        let (step_y, mut t_max_y, t_delta_y) = if d.y > 1e-18 {
            let next = self.min.y + (cy + 1) as f64 * self.cell;
            (1isize, (next - a.y) / d.y, self.cell / d.y)
        } else if d.y < -1e-18 {
            let next = self.min.y + cy as f64 * self.cell;
            (-1isize, (next - a.y) / d.y, -self.cell / d.y)
        } else {
            (0isize, f64::INFINITY, f64::INFINITY)
        };
        let (step_z, mut t_max_z, t_delta_z) = if d.z > 1e-18 {
            let next = self.min.z + (cz + 1) as f64 * self.cell;
            (1isize, (next - a.z) / d.z, self.cell / d.z)
        } else if d.z < -1e-18 {
            let next = self.min.z + cz as f64 * self.cell;
            (-1isize, (next - a.z) / d.z, -self.cell / d.z)
        } else {
            (0isize, f64::INFINITY, f64::INFINITY)
        };

        let t_limit = t_exit + 1e-12;
        loop {
            let cell_idx = ((cx as usize) * d1u + (cy as usize)) * d2u + (cz as usize);
            let start_i = self.cell_offsets[cell_idx] as usize;
            let end_i = self.cell_offsets[cell_idx + 1] as usize;
            for &ti in &self.cell_tris[start_i..end_i] {
                let ti = ti as usize;
                if stamp[ti] == cur_tick {
                    continue;
                }
                stamp[ti] = cur_tick;
                if skip_fn(ti) {
                    continue;
                }
                if let Some((t, _, _)) = crate::fit::ray_triangle_hit(a, d, self.tris[ti], 1e-6) {
                    if t < 1.0 - 1e-6 {
                        return true;
                    }
                }
            }
            if t_max_x <= t_max_y && t_max_x <= t_max_z {
                if t_max_x > t_limit {
                    break;
                }
                cx += step_x;
                if cx < 0 || cx >= d0 {
                    break;
                }
                t_max_x += t_delta_x;
            } else if t_max_y <= t_max_z {
                if t_max_y > t_limit {
                    break;
                }
                cy += step_y;
                if cy < 0 || cy >= d1 {
                    break;
                }
                t_max_y += t_delta_y;
            } else {
                if t_max_z > t_limit {
                    break;
                }
                cz += step_z;
                if cz < 0 || cz >= d2 {
                    break;
                }
                t_max_z += t_delta_z;
            }
        }
        false
    }

    /// Does the open segment `a`-`b` cross any triangle, other than those `skip` accepts?
    pub fn segment_blocked(
        &self,
        a: Vec3,
        b: Vec3,
        skip: &dyn Fn(usize) -> bool,
        stamp: &mut Vec<u32>,
        tick: &mut u32,
    ) -> bool {
        self.segment_blocked_with(a, b, &[], |ti| skip(ti), stamp, tick)
    }

    /// Fast path when skipped triangles are known as a slice of triangle indices (pre-stamped).
    #[inline]
    pub fn segment_blocked_skip(
        &self,
        a: Vec3,
        b: Vec3,
        skip: &[u32],
        stamp: &mut [u32],
        tick: &mut u32,
    ) -> bool {
        self.segment_blocked_with(a, b, skip, |_| false, stamp, tick)
    }
}

/// Reusable scratch buffers for `solve_cg_csr` across bones of a component.
struct CgScratch {
    row_ptr: Vec<u32>,
    col_idx: Vec<u32>,
    col_wt: Vec<f64>,
    diag: Vec<f64>,
    x: Vec<f64>,
    r: Vec<f64>,
    z: Vec<f64>,
    p: Vec<f64>,
    ap: Vec<f64>,
}

impl CgScratch {
    fn new() -> Self {
        Self {
            row_ptr: Vec::new(),
            col_idx: Vec::new(),
            col_wt: Vec::new(),
            diag: Vec::new(),
            x: Vec::new(),
            r: Vec::new(),
            z: Vec::new(),
            p: Vec::new(),
            ap: Vec::new(),
        }
    }
}

/// Solve `(L + diag(h)) x = rhs` on an active subset using flat CSR adjacency and
/// Jacobi-preconditioned conjugate gradients. Executes the same floating-point operations in
/// the same order as the dense-lookup version.
#[allow(clippy::too_many_arguments)]
fn solve_cg_csr(
    active: &[usize],
    global_to_local: &[u32],
    adj_offsets: &[u32],
    adj_nb: &[u32],
    adj_wt: &[f64],
    adj_diag_sum: &[f64],
    active_h: &[f64],
    rhs: &[f64],
    sc: &mut CgScratch,
) {
    let n = active.len();
    sc.row_ptr.clear();
    sc.row_ptr.reserve(n + 1);
    sc.col_idx.clear();
    sc.col_wt.clear();
    sc.diag.clear();
    sc.diag.reserve(n);

    // Build compact CSR for the active subgraph in exact neighbor order.
    sc.row_ptr.push(0);
    for (i, &v) in active.iter().enumerate() {
        sc.diag.push(adj_diag_sum[v] + active_h[i]);
        let start = adj_offsets[v] as usize;
        let end = adj_offsets[v + 1] as usize;
        for e in start..end {
            let j = global_to_local[adj_nb[e] as usize];
            if j != u32::MAX {
                sc.col_idx.push(j);
                sc.col_wt.push(adj_wt[e]);
            }
        }
        sc.row_ptr.push(sc.col_idx.len() as u32);
    }

    let row_ptr = &sc.row_ptr;
    let col_idx = &sc.col_idx;
    let col_wt = &sc.col_wt;
    let diag = &sc.diag;

    sc.x.resize(n, 0.0);
    sc.r.resize(n, 0.0);
    sc.z.resize(n, 0.0);
    sc.p.resize(n, 0.0);
    sc.ap.resize(n, 0.0);

    // Start from rhs / diag (the heat-only answer).
    for i in 0..n {
        sc.x[i] = if diag[i] > 0.0 { rhs[i] / diag[i] } else { 0.0 };
    }
    // ap = A * x
    for i in 0..n {
        let mut s = diag[i] * sc.x[i];
        let start = row_ptr[i] as usize;
        let end = row_ptr[i + 1] as usize;
        for e in start..end {
            s -= col_wt[e] * sc.x[col_idx[e] as usize];
        }
        sc.ap[i] = s;
    }
    let mut rz = 0.0_f64;
    let mut rn_sq = 0.0_f64;
    let mut rhs_sq = 0.0_f64;
    for i in 0..n {
        let ri = rhs[i] - sc.ap[i];
        sc.r[i] = ri;
        rn_sq += ri * ri;
        let zi = if diag[i] > 0.0 { ri / diag[i] } else { ri };
        sc.z[i] = zi;
        sc.p[i] = zi;
        rz += ri * zi;
        rhs_sq += rhs[i] * rhs[i];
    }
    let rhs_norm = rhs_sq.sqrt().max(1e-30);
    for _ in 0..CG_MAX_ITERS {
        if rn_sq.sqrt() / rhs_norm < CG_TOL {
            break;
        }
        let mut pap = 0.0_f64;
        for i in 0..n {
            let mut s = diag[i] * sc.p[i];
            let start = row_ptr[i] as usize;
            let end = row_ptr[i + 1] as usize;
            for e in start..end {
                s -= col_wt[e] * sc.p[col_idx[e] as usize];
            }
            sc.ap[i] = s;
            pap += sc.p[i] * s;
        }
        if pap.abs() < 1e-300 {
            break;
        }
        let alpha = rz / pap;
        rn_sq = 0.0;
        let mut rz_new = 0.0_f64;
        for i in 0..n {
            sc.x[i] += alpha * sc.p[i];
            let ri = sc.r[i] - alpha * sc.ap[i];
            sc.r[i] = ri;
            rn_sq += ri * ri;
            let zi = if diag[i] > 0.0 { ri / diag[i] } else { ri };
            sc.z[i] = zi;
            rz_new += ri * zi;
        }
        let beta = rz_new / rz.max(1e-300);
        rz = rz_new;
        for i in 0..n {
            sc.p[i] = sc.z[i] + beta * sc.p[i];
        }
    }
}

/// Per-welded-vertex weights `(bone index, weight)` for `bones` of `skel`.
pub fn vertex_weights(skel: &Skeleton, bones: &[usize], w: &Welded) -> Vec<Vec<(usize, f64)>> {
    let n = w.verts.len();
    if n == 0 || bones.is_empty() {
        return vec![Vec::new(); n];
    }
    let tris: Vec<[Vec3; 3]> = w.corner.iter().map(|c| [w.verts[c[0]], w.verts[c[1]], w.verts[c[2]]]).collect();
    let grid = TriGrid::new(&tris);
    // Triangles round each vertex, to skip in its own visibility tests.
    let mut incident: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (ti, c) in w.corner.iter().enumerate() {
        let t = ti as u32;
        incident[c[0]].push(t);
        if c[1] != c[0] {
            incident[c[1]].push(t);
        }
        if c[2] != c[0] && c[2] != c[1] {
            incident[c[2]].push(t);
        }
    }
    let segs: Vec<(Vec3, Vec3)> = bones.iter().map(|&b| (skel.bones[b].head, skel.bones[b].tail)).collect();
    let seg_ab: Vec<(Vec3, f64)> = segs
        .iter()
        .map(|&(a, b)| {
            let ab = b.sub(a);
            (ab, ab.length_sq())
        })
        .collect();
    // A bone whose child continues from its tail: points past that tail (a heel below the ankle,
    // the point of an elbow) belong to the child, not half to each.
    let continued: Vec<bool> = bones
        .iter()
        .map(|&b| {
            let tail = skel.bones[b].tail;
            bones.iter().any(|&c| skel.parent_indices[c] == Some(b) && skel.bones[c].head.sub(tail).length() < 1e-6)
        })
        .collect();
    // A child bone whose parent is also bound: points behind its head (e.g. the flank above the
    // hip joint for an upper leg) sit on the parent's side of the joint.
    let has_parent: Vec<bool> = bones
        .iter()
        .map(|&b| skel.parent_indices[b].is_some_and(|p| bones.contains(&p)))
        .collect();
    let mut stamp = vec![0u32; tris.len()];
    let mut tick = 0u32;
    let mut nearest = vec![0usize; n];
    let mut near_dist = vec![0.0f64; n];
    let mut heat = vec![0.0f64; n];
    let mut ds: Vec<(f64, usize, Vec3, f64)> = Vec::with_capacity(segs.len());
    for v in 0..n {
        let p = w.verts[v];
        ds.clear();
        let mut best = (f64::INFINITY, usize::MAX, Vec3::ZERO, 0.0_f64);
        for (k, (&(a, _b), &(ab, l2))) in segs.iter().zip(&seg_ab).enumerate() {
            let dot = p.sub(a).dot(ab);
            let u = if l2 > 1e-18 { (dot / l2).clamp(0.0, 1.0) } else { 0.0 };
            let c = a.add(ab.scale(u));
            let d = p.sub(c).length();
            let rank = if continued[k] && dot > l2 {
                d * PAST_TAIL
            } else if has_parent[k] && dot < 0.0 {
                d * PAST_HEAD
            } else {
                d
            };
            let entry = (rank, k, c, d);
            ds.push(entry);
            if rank.total_cmp(&best.0).then(k.cmp(&best.1)).is_lt() {
                best = entry;
            }
        }
        // The nearest bone this vertex can see (a bone behind other skin, such as an arm held
        // against the ribs, is passed over). Test the top-ranked bone first so the common
        // visible case skips sorting all bones; if it is blocked, sort and scan in rank order.
        let min_d = best.3.max(0.004);
        let inc = &incident[v];
        let mut pick: Option<(usize, f64)> = None;
        if !grid.segment_blocked_skip(p, best.2, inc, &mut stamp, &mut tick) {
            pick = Some((best.1, best.3));
        } else {
            let vis_limit = min_d * VIS_MAX_RATIO;
            ds.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            for &(_, k, c, d) in ds.iter().skip(1) {
                if d > vis_limit {
                    break;
                }
                if !grid.segment_blocked_skip(p, c, inc, &mut stamp, &mut tick) {
                    pick = Some((k, d));
                    break;
                }
            }
        }
        if let Some((k, d)) = pick {
            nearest[v] = k;
            let d = d.max(0.004);
            near_dist[v] = d;
            heat[v] = HEAT_STIFFNESS / (d * d);
        } else {
            nearest[v] = best.1;
            near_dist[v] = min_d;
            heat[v] = 0.0;
        }
    }
    // Characteristic skin radius per bone (80th percentile of distance among its own heated
    // vertices), so a thin limb bone's reach is bounded by its own girth rather than the torso's.
    let mut bone_dists: Vec<Vec<f64>> = vec![Vec::new(); bones.len()];
    for v in 0..n {
        if heat[v] > 0.0 {
            bone_dists[nearest[v]].push(near_dist[v]);
        }
    }
    let bone_radius: Vec<f64> = bone_dists
        .iter_mut()
        .map(|ds| {
            if ds.is_empty() {
                0.0
            } else {
                ds.sort_by(|a, b| a.total_cmp(b));
                ds[(ds.len() * 4) / 5].max(0.008)
            }
        })
        .collect();
    let es = edges(w);
    // Build global CSR adjacency preserving exact edge iteration order.
    let mut deg = vec![0u32; n];
    for &(a, b) in &es {
        deg[a] += 1;
        deg[b] += 1;
    }
    let mut adj_offsets = Vec::with_capacity(n + 1);
    let mut total_adj = 0u32;
    for &d in &deg {
        adj_offsets.push(total_adj);
        total_adj += d;
    }
    adj_offsets.push(total_adj);
    let mut adj_nb = vec![0u32; total_adj as usize];
    let mut adj_wt = vec![0.0_f64; total_adj as usize];
    let mut adj_diag_sum = vec![0.0_f64; n];
    let mut cursor = adj_offsets[..n].to_vec();
    for &(a, b) in &es {
        let l2 = w.verts[a].sub(w.verts[b]).length_sq().max(1e-10);
        let wt = 1.0 / l2;
        let pa = cursor[a] as usize;
        adj_nb[pa] = b as u32;
        adj_wt[pa] = wt;
        adj_diag_sum[a] += wt;
        cursor[a] = (pa + 1) as u32;

        let pb = cursor[b] as usize;
        adj_nb[pb] = a as u32;
        adj_wt[pb] = wt;
        adj_diag_sum[b] += wt;
        cursor[b] = (pb + 1) as u32;
    }

    let (comp, ncomp) = components(n, &es);
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); ncomp];
    for v in 0..n {
        members[comp[v]].push(v);
    }
    let mut out: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut global_to_local = vec![u32::MAX; n];
    let mut sc = CgScratch::new();
    let mut active: Vec<usize> = Vec::new();
    let mut active_pos: Vec<usize> = Vec::new();
    let mut active_h: Vec<f64> = Vec::new();
    let mut rhs: Vec<f64> = Vec::new();
    for verts in &members {
        // Fallback if an entire component had no visible bone from any vertex.
        if verts.iter().all(|&v| heat[v] == 0.0) {
            for &v in verts {
                let d = near_dist[v].max(0.004);
                heat[v] = HEAT_STIFFNESS / (d * d);
            }
        }
        let mut used: Vec<usize> = verts
            .iter()
            .filter(|&&v| heat[v] > 0.0)
            .map(|&v| nearest[v])
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut per_bone: Vec<(usize, Vec<f64>)> = Vec::with_capacity(used.len());
        if used.len() == 1 {
            per_bone.push((used[0], vec![1.0; verts.len()]));
        } else {
            for &k in &used {
                let (a, _b) = segs[k];
                let (ab, l2) = seg_ab[k];
                let r_k = bone_radius[k].max(0.008);
                let reach_k = REACH_MULT * r_k;
                let prune_k = PRUNE_MULT * r_k;
                // Keep vertices within the outer prune radius (or heated by bone `k`), applying a
                // smooth C^1 far-field sink past `REACH_MULT` and a finite occlusion sink when
                // bone `k` is not visible from `v`. This drives distant/occluded bones smoothly
                // to zero without creating single-edge cliffs at concave creases.
                active.clear();
                active_pos.clear();
                active_h.clear();
                rhs.clear();
                for (i, &v) in verts.iter().enumerate() {
                    if nearest[v] == k && heat[v] > 0.0 {
                        global_to_local[v] = active.len() as u32;
                        active.push(v);
                        active_pos.push(i);
                        active_h.push(heat[v]);
                        rhs.push(heat[v]);
                        continue;
                    }
                    let p = w.verts[v];
                    let dot = p.sub(a).dot(ab);
                    let u = if l2 > 1e-18 { (dot / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let c = a.add(ab.scale(u));
                    let d = p.sub(c).length();
                    let d_eff = if has_parent[k] && dot < 0.0 {
                        d * PAST_HEAD
                    } else {
                        d
                    };
                    let nd = near_dist[v].max(0.004);
                    if d_eff > prune_k || d_eff > PRUNE_MULT * nd {
                        continue;
                    }
                    let mut extra_sink = 0.0;
                    let ex_bone = ((d_eff - reach_k) / r_k).max(0.0);
                    let ex_near = ((d_eff - REACH_MULT * nd) / nd).max(0.0);
                    let excess = ex_bone.max(ex_near);
                    if excess > 0.0 {
                        extra_sink += (HEAT_STIFFNESS * 12.0 * excess * excess) / (nd * nd);
                    }
                    // Apply a smooth occlusion sink when `v` cannot see bone `k` past a small
                    // joint margin (`1.35 * nd`), so tight concave joint folds stay smooth while
                    // cross-gap leakage (arm/ribs, thigh/thigh) decays cleanly to zero.
                    if heat[v] > 0.0 && d > 1.35 * nd {
                        let inc = &incident[v];
                        if grid.segment_blocked_skip(p, c, inc, &mut stamp, &mut tick) {
                            let ramp = ((d / nd - 1.35) / 0.35).clamp(0.0, 1.0);
                            extra_sink += (HEAT_STIFFNESS * 8.0 * ramp) / (nd * nd);
                        }
                    }
                    global_to_local[v] = active.len() as u32;
                    active.push(v);
                    active_pos.push(i);
                    active_h.push(heat[v] + extra_sink);
                    rhs.push(0.0);
                }
                solve_cg_csr(
                    &active,
                    &global_to_local,
                    &adj_offsets,
                    &adj_nb,
                    &adj_wt,
                    &adj_diag_sum,
                    &active_h,
                    &rhs,
                    &mut sc,
                );
                for &v in &active {
                    global_to_local[v] = u32::MAX;
                }
                let mut x_full = vec![0.0; verts.len()];
                for (ai, &i) in active_pos.iter().enumerate() {
                    x_full[i] = sc.x[ai];
                }
                per_bone.push((k, x_full));
            }
        }
        // Rigid piece: most of its weight on one bone.
        let total: f64 = per_bone.iter().map(|(_, x)| x.iter().map(|v| v.max(0.0)).sum::<f64>()).sum();
        let mut best = (0usize, -1.0f64);
        for (k, x) in &per_bone {
            let s: f64 = x.iter().map(|v| v.max(0.0)).sum();
            if s > best.1 + 1e-12 {
                best = (*k, s);
            }
        }
        if total > 0.0 && best.1 / total >= RIGID_SHARE {
            for &v in verts {
                out[v] = vec![(bones[best.0], 1.0)];
            }
            continue;
        }
        for (i, &v) in verts.iter().enumerate() {
            let mut ws: Vec<(usize, f64)> = per_bone
                .iter()
                .map(|(k, x)| (bones[*k], x[i].clamp(0.0, 1.0)))
                .filter(|(_, x)| *x > 0.0)
                .collect();
            ws.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            let s: f64 = ws.iter().map(|x| x.1).sum();
            if s <= 1e-12 {
                out[v] = vec![(bones[nearest[v]], 1.0)];
                continue;
            }
            for x in ws.iter_mut() {
                x.1 /= s;
            }
            // C^0-continuous cutoff: subtract the larger of MIN_WEIGHT and the 5th bone's weight
            // (clamped below half the top weight) so crossing the top-4 boundary or MIN_WEIGHT
            // fades smoothly to zero instead of jumping across a single mesh edge.
            let fifth = ws.get(4).map(|x| x.1).unwrap_or(0.0);
            let floor = MIN_WEIGHT.max(fifth).min(ws[0].1 * 0.5);
            ws.truncate(4);
            for x in ws.iter_mut() {
                x.1 = (x.1 - floor).max(0.0);
            }
            ws.retain(|x| x.1 > 1e-9);
            if ws.is_empty() {
                out[v] = vec![(bones[nearest[v]], 1.0)];
            } else {
                out[v] = ws;
            }
        }
    }
    out
}

/// Pack a vertex's weights into four joints and four f32 weights summing to exactly 1.
pub fn pack4(ws: &[(usize, f64)]) -> ([u16; 4], [f32; 4]) {
    let mut j = [0u16; 4];
    let mut f = [0.0f32; 4];
    let s: f64 = ws.iter().take(4).map(|x| x.1).sum();
    let mut fs = 0.0f32;
    for (slot, &(b, x)) in ws.iter().take(4).enumerate() {
        j[slot] = b as u16;
        f[slot] = clean_zero_f32((x / s.max(1e-30)) as f32);
        fs += f[slot];
    }
    if fs > 0.0 {
        f[0] = clean_zero_f32(f[0] + (1.0 - fs));
    } else {
        f[0] = 1.0;
    }
    (j, f)
}

/// Automatic weights for a triangle soup: per triangle, three corners of four joints and weights.
pub fn auto_skin_triangles(
    skel: &Skeleton,
    bones: &[usize],
    triangles: &[Triangle],
) -> (Vec<[[u16; 4]; 3]>, Vec<[[f32; 4]; 3]>) {
    let w = weld(triangles);
    let vw = vertex_weights(skel, bones, &w);
    let packed: Vec<([u16; 4], [f32; 4])> = vw.iter().map(|ws| pack4(ws)).collect();
    let mut tj = Vec::with_capacity(triangles.len());
    let mut tw = Vec::with_capacity(triangles.len());
    for c in &w.corner {
        tj.push([packed[c[0]].0, packed[c[1]].0, packed[c[2]].0]);
        tw.push([packed[c[0]].1, packed[c[1]].1, packed[c[2]].1]);
    }
    (tj, tw)
}

/// Placeholder weights for card parts (nearest bone), replaced by the body's weights afterwards.
pub fn nearest_bone_triangles(
    skel: &Skeleton,
    bones: &[usize],
    triangles: &[Triangle],
) -> (Vec<[[u16; 4]; 3]>, Vec<[[f32; 4]; 3]>) {
    let mut tj = Vec::with_capacity(triangles.len());
    let mut tw = Vec::with_capacity(triangles.len());
    for t in triangles {
        let mut j = [[0u16; 4]; 3];
        let mut f = [[0.0f32; 4]; 3];
        for k in 0..3 {
            let mut best = (f64::INFINITY, bones.first().copied().unwrap_or(0));
            for &b in bones {
                let (d, _) = segment_closest(t.v[k], skel.bones[b].head, skel.bones[b].tail);
                if d < best.0 - 1e-12 {
                    best = (d, b);
                }
            }
            j[k][0] = best.1 as u16;
            f[k][0] = 1.0;
        }
        tj.push(j);
        tw.push(f);
    }
    (tj, tw)
}

/// Fur, hair and feather cards on an automatically skinned body take the body's weights at the
/// nearest body vertex (then `pin_card_weights` gives each card its root's weights), so cards stay
/// on the skin they grow from.
pub fn cards_take_body_weights(meshes: &mut [PartMesh]) {
    use crate::rig::SkinBinding;
    let is_auto_card = |pm: &PartMesh| {
        matches!(pm.skin_data.as_ref().map(|s| &s.binding), Some(SkinBinding::Auto { cards: true, .. }))
    };
    if !meshes.iter().any(is_auto_card) {
        return;
    }
    // Body vertices with weights, per skeleton.
    let mut bodies: Vec<(usize, Vec3, [u16; 4], [f32; 4])> = Vec::new();
    for pm in meshes.iter() {
        let Some(sd) = pm.skin_data.as_ref() else { continue };
        if !matches!(sd.binding, SkinBinding::Auto { cards: false, .. }) {
            continue;
        }
        for (ti, t) in pm.triangles.iter().enumerate() {
            for k in 0..3 {
                bodies.push((sd.skeleton_index, t.v[k], sd.tri_joints[ti][k], sd.tri_weights[ti][k]));
            }
        }
    }
    if bodies.is_empty() {
        return;
    }
    // Hash grid of body vertices.
    let cell = 0.02;
    let key = |p: Vec3| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, b) in bodies.iter().enumerate() {
        grid.entry(key(b.1)).or_default().push(i);
    }
    let nearest = |si: usize, p: Vec3| -> Option<usize> {
        let k = key(p);
        for r in 1..=12i64 {
            let mut best: Option<(f64, usize)> = None;
            for x in -r..=r {
                for y in -r..=r {
                    for z in -r..=r {
                        if let Some(list) = grid.get(&(k.0 + x, k.1 + y, k.2 + z)) {
                            for &i in list {
                                if bodies[i].0 != si {
                                    continue;
                                }
                                let d = bodies[i].1.sub(p).length_sq();
                                if best.is_none_or(|(bd, bi)| d < bd - 1e-15 || ((d - bd).abs() <= 1e-15 && i < bi)) {
                                    best = Some((d, i));
                                }
                            }
                        }
                    }
                }
            }
            if let Some((d, i)) = best {
                if d.sqrt() <= (r as f64) * cell {
                    return Some(i);
                }
                if r == 12 {
                    return Some(i);
                }
            }
        }
        None
    };
    for pm in meshes.iter_mut() {
        if !is_auto_card(pm) {
            continue;
        }
        let tris = pm.triangles.clone();
        let Some(sd) = pm.skin_data.as_mut() else { continue };
        let si = sd.skeleton_index;
        for (ti, t) in tris.iter().enumerate() {
            for k in 0..3 {
                if let Some(i) = nearest(si, t.v[k]) {
                    sd.tri_joints[ti][k] = bodies[i].2;
                    sd.tri_weights[ti][k] = bodies[i].3;
                }
            }
        }
    }
}
