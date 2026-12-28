//! Slice 29 (printing): one closed, 2-manifold, outward-facing solid from many overlapping closed
//! parts.
//!
//! 1. **Winding numbers along rays.** Rays run along each axis through the grid lines. Every
//!    triangle is rasterised onto the rays it crosses with exact integer edge tests and a
//!    top-left fill rule, so a ray through a shared edge or vertex is counted once. Along each ray
//!    the winding number of the added parts (minus the subtracted ones) tells inside from outside
//!    at every grid point: overlapping closed parts union for free.
//! 2. **Marching cubes with a consistent face rule.** A table generated from the face pairings
//!    (an ambiguous face always joins its two inside corners) gives every cell its polygons with
//!    an outward winding. Each vertex sits on a grid edge at the exact ray crossing, so the result
//!    is closed and 2-manifold by construction.
//! 3. **Decimation with an error bound.** Edge collapses under a quadric error bound (in cells),
//!    the manifold link condition and a normal-flip guard; colour borders are kept.
//!
//! Everything runs in grid units (one cell = `h` print units).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::sync::OnceLock;

use crate::print_grid::{BitGrid, Grid};

/// A source triangle in print units, with the part and colour it came from.
#[derive(Debug, Clone, Copy)]
pub struct SrcTri {
    pub v: [[f64; 3]; 3],
    pub part: u32,
    pub colour: u32,
}

/// One crossing of a ray with the surface, in order along the ray.
#[derive(Debug, Clone, Copy)]
pub struct Crossing {
    /// Grid coordinate along the ray's axis.
    pub t: f32,
    pub part: u32,
    pub colour: u32,
    /// Inside before and after this crossing (moving along +axis).
    pub before: bool,
    pub after: bool,
}

/// All crossings of the rays along one axis, ray by ray.
pub struct AxisCrossings {
    pub axis: usize,
    /// `offsets[r]..offsets[r + 1]` are ray `r`'s crossings.
    pub offsets: Vec<u32>,
    pub items: Vec<Crossing>,
}

impl AxisCrossings {
    pub fn ray(&self, r: usize) -> &[Crossing] {
        &self.items[self.offsets[r] as usize..self.offsets[r + 1] as usize]
    }
}

/// Inside bits on the grid points and the exact crossings along every axis.
pub struct RayField {
    pub bits: BitGrid,
    pub axes: Vec<AxisCrossings>,
}

/// The two axes across a ray along `a`, in right-handed order.
#[inline]
pub fn cross_axes(a: usize) -> (usize, usize) {
    ((a + 1) % 3, (a + 2) % 3)
}

/// Index of the ray along axis `a` through grid line `(iu, iv)`.
#[inline]
pub fn ray_index(grid_n: [usize; 3], a: usize, iu: usize, iv: usize) -> usize {
    let (_, v) = cross_axes(a);
    iu * grid_n[v] + iv
}

const FIX: f64 = 65536.0;

struct RawCross {
    ray: u32,
    t: f32,
    sign: i8,
    sub: bool,
    part: u32,
    colour: u32,
}

fn rasterise_axis(grid: &Grid, add: &[SrcTri], sub: &[SrcTri], a: usize) -> AxisCrossings {
    let (u, v) = cross_axes(a);
    let nu = grid.n[u];
    let nv = grid.n[v];
    let mut raw: Vec<RawCross> = Vec::new();
    let emit =|tri: &SrcTri, is_sub: bool, raw: &mut Vec<RawCross>| {
        let g = [grid.to_grid(tri.v[0]), grid.to_grid(tri.v[1]), grid.to_grid(tri.v[2])];
        let mut pu = [0i64; 3];
        let mut pv = [0i64; 3];
        let mut pa = [0f64; 3];
        for k in 0..3 {
            pu[k] = (g[k][u] * FIX).round() as i64;
            pv[k] = (g[k][v] * FIX).round() as i64;
            pa[k] = g[k][a];
        }
        let area2 = (pu[1] - pu[0]) * (pv[2] - pv[0]) - (pv[1] - pv[0]) * (pu[2] - pu[0]);
        if area2 == 0 {
            return;
        }
        // A triangle facing +a is where a ray moving along +a leaves the solid.
        let sign: i8 = if area2 > 0 { -1 } else { 1 };
        if area2 < 0 {
            pu.swap(1, 2);
            pv.swap(1, 2);
            pa.swap(1, 2);
        }
        let min_u = pu.iter().copied().min().unwrap_or(0);
        let max_u = pu.iter().copied().max().unwrap_or(0);
        let min_v = pv.iter().copied().min().unwrap_or(0);
        let max_v = pv.iter().copied().max().unwrap_or(0);
        let fix = FIX as i64;
        let iu0 = div_ceil_i64(min_u, fix).max(0);
        let iu1 = max_u.div_euclid(fix).min(nu as i64 - 1);
        let iv0 = div_ceil_i64(min_v, fix).max(0);
        let iv1 = max_v.div_euclid(fix).min(nv as i64 - 1);
        if iu0 > iu1 || iv0 > iv1 {
            return;
        }
        let edge_in = |k0: usize, k1: usize, e: i64| -> bool {
            if e > 0 {
                return true;
            }
            if e < 0 {
                return false;
            }
            let du = pu[k1] - pu[k0];
            let dv = pv[k1] - pv[k0];
            dv > 0 || (dv == 0 && du < 0)
        };
        for iu in iu0..=iu1 {
            let px = iu * fix;
            for iv in iv0..=iv1 {
                let py = iv * fix;
                let w0 = (pu[2] - pu[1]) * (py - pv[1]) - (pv[2] - pv[1]) * (px - pu[1]);
                if !edge_in(1, 2, w0) {
                    continue;
                }
                let w1 = (pu[0] - pu[2]) * (py - pv[2]) - (pv[0] - pv[2]) * (px - pu[2]);
                if !edge_in(2, 0, w1) {
                    continue;
                }
                let w2 = (pu[1] - pu[0]) * (py - pv[0]) - (pv[1] - pv[0]) * (px - pu[0]);
                if !edge_in(0, 1, w2) {
                    continue;
                }
                let (f0, f1, f2) = (w0 as f64, w1 as f64, w2 as f64);
                let s = f0 + f1 + f2;
                if s <= 0.0 {
                    continue;
                }
                let t = (f0 * pa[0] + f1 * pa[1] + f2 * pa[2]) / s;
                raw.push(RawCross {
                    ray: (iu as usize * nv + iv as usize) as u32,
                    t: t as f32,
                    sign,
                    sub: is_sub,
                    part: tri.part,
                    colour: tri.colour,
                });
            }
        }
    };
    for tri in add {
        emit(tri, false, &mut raw);
    }
    for tri in sub {
        emit(tri, true, &mut raw);
    }
    // Stable sort: equal (ray, t) keep their insertion order, which is deterministic.
    raw.sort_by(|x, y| x.ray.cmp(&y.ray).then(x.t.partial_cmp(&y.t).unwrap_or(Ordering::Equal)));
    let nrays = nu * nv;
    let mut offsets = vec![0u32; nrays + 1];
    for r in &raw {
        offsets[r.ray as usize + 1] += 1;
    }
    for i in 0..nrays {
        offsets[i + 1] += offsets[i];
    }
    let mut items = Vec::with_capacity(raw.len());
    let mut out_offsets = vec![0u32; nrays + 1];
    let mut sums: Vec<(u32, bool, i32)> = Vec::new();
    for r in 0..nrays {
        let (s, end) = (offsets[r] as usize, offsets[r + 1] as usize);
        // A part whose crossings do not balance on this ray has a crack the ray went through:
        // leave that part out of this ray rather than fill the rest of the ray.
        sums.clear();
        for c in &raw[s..end] {
            match sums.iter_mut().find(|x| x.0 == c.part && x.1 == c.sub) {
                Some(x) => x.2 += c.sign as i32,
                None => sums.push((c.part, c.sub, c.sign as i32)),
            }
        }
        let mut w_add = 0i32;
        let mut w_sub = 0i32;
        for c in &raw[s..end] {
            if sums.iter().any(|x| x.0 == c.part && x.1 == c.sub && x.2 != 0) {
                continue;
            }
            let before = w_add > 0 && w_sub <= 0;
            if c.sub {
                w_sub += c.sign as i32;
            } else {
                w_add += c.sign as i32;
            }
            let after = w_add > 0 && w_sub <= 0;
            items.push(Crossing {
                t: c.t,
                part: c.part,
                colour: c.colour,
                before,
                after,
            });
        }
        out_offsets[r + 1] = items.len() as u32;
    }
    AxisCrossings {
        axis: a,
        offsets: out_offsets,
        items,
    }
}

#[inline]
fn div_ceil_i64(a: i64, b: i64) -> i64 {
    -((-a).div_euclid(b))
}

/// Cast rays along all three axes; inside bits come from the rays along z.
pub fn raycast(grid: &Grid, add: &[SrcTri], sub: &[SrcTri]) -> RayField {
    // Slice 29d: at most MW_PRINT_THREADS at once.
    let axes: Vec<AxisCrossings> = crate::print_threads::jobs(3, |a| rasterise_axis(grid, add, sub, a));
    // Inside bits by a majority of the three directions: a ray that slips through a crack in one
    // direction is outvoted by the other two.
    let bx = axis_bits(grid.n, &axes[0]);
    let by = axis_bits(grid.n, &axes[1]);
    let bz = axis_bits(grid.n, &axes[2]);
    let mut bits = BitGrid::new(grid.n);
    for (o, ((x, y), z)) in bits.words.iter_mut().zip(bx.words.iter().zip(by.words.iter()).zip(bz.words.iter())) {
        *o = (x & y) | (y & z) | (x & z);
    }
    RayField { bits, axes }
}

/// Inside bits as the rays along one axis see them (a grid point is inside when the last crossing
/// before it leaves the ray inside).
pub fn axis_bits(n: [usize; 3], ac: &AxisCrossings) -> BitGrid {
    let a = ac.axis;
    let (u, v) = cross_axes(a);
    let mut bits = BitGrid::new(n);
    for iu in 0..n[u] {
        for iv in 0..n[v] {
            let ray = ac.ray(iu * n[v] + iv);
            if ray.is_empty() {
                continue;
            }
            let mut p = [0usize; 3];
            p[u] = iu;
            p[v] = iv;
            for (ci, c) in ray.iter().enumerate() {
                if !c.after {
                    continue;
                }
                // Inside from the first grid point after this crossing up to the next crossing.
                let start = (c.t.floor() as i64 + 1).max(0) as usize;
                let stop_t = ray.get(ci + 1).map(|d| d.t).unwrap_or(n[a] as f32);
                let mut k = start;
                while k < n[a] && (k as f32) <= stop_t {
                    p[a] = k;
                    bits.set(p[0], p[1], p[2], true);
                    k += 1;
                }
            }
        }
    }
    bits
}

/// Where a grid edge with a sign change is crossed, and by which part.
#[derive(Debug, Clone, Copy)]
pub struct EdgeHit {
    /// Fraction along the edge from its lower grid point (0..1).
    pub t: f64,
    pub part: u32,
    pub colour: u32,
}

impl RayField {
    /// The crossing on grid edge `(axis, i, j, k)` -> `+axis`, consistent with `want_after` (the
    /// inside state at the upper end). Falls back to the edge's middle.
    pub fn edge_hit(&self, axis: usize, p: [usize; 3], want_after: bool) -> EdgeHit {
        let (u, v) = cross_axes(axis);
        let r = ray_index(self.bits.n, axis, p[u], p[v]);
        let ray = self.axes[axis].ray(r);
        let lo = p[axis] as f32;
        let hi = lo + 1.0;
        let start = ray.partition_point(|c| c.t < lo);
        let mut best: Option<&Crossing> = None;
        let mut any: Option<&Crossing> = None;
        for c in &ray[start..] {
            if c.t >= hi {
                break;
            }
            any = Some(c);
            if c.after == want_after && c.before != want_after {
                best = Some(c);
            }
        }
        match best.or(any) {
            Some(c) => EdgeHit {
                t: (c.t as f64 - lo as f64).clamp(0.0, 1.0),
                part: c.part,
                colour: c.colour,
            },
            None => EdgeHit {
                t: 0.5,
                part: u32::MAX,
                colour: u32::MAX,
            },
        }
    }
}

// ------------------------------------------------------------------ marching cubes table

/// Corner `c` of a cell sits at `(c & 1, (c >> 1) & 1, (c >> 2) & 1)`.
#[inline]
fn corner_pos(c: usize) -> [f64; 3] {
    [(c & 1) as f64, ((c >> 1) & 1) as f64, ((c >> 2) & 1) as f64]
}

/// Cell edge `e` joins corners `EDGE_CORNERS[e]`; edges 0-3 run along x, 4-7 along y, 8-11 along z.
pub const EDGE_CORNERS: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// Axis and lower corner offset of cell edge `e`.
#[inline]
pub fn edge_axis_offset(e: usize) -> (usize, [usize; 3]) {
    let (c0, _) = EDGE_CORNERS[e];
    let axis = e / 4;
    (axis, [c0 & 1, (c0 >> 1) & 1, (c0 >> 2) & 1])
}

/// Oriented polygons (cycles of cell edges) of each of the 256 corner configurations.
pub struct McTable {
    pub polys: Vec<Vec<Vec<u8>>>,
}

pub fn mc_table() -> &'static McTable {
    static TABLE: OnceLock<McTable> = OnceLock::new();
    TABLE.get_or_init(build_mc_table)
}

fn build_mc_table() -> McTable {
    let mut polys = Vec::with_capacity(256);
    for config in 0..256usize {
        let inside = |c: usize| (config >> c) & 1 == 1;
        let crossing: Vec<bool> = EDGE_CORNERS
            .iter()
            .map(|&(a, b)| inside(a) != inside(b))
            .collect();
        let mut next: [i8; 12] = [-1; 12];
        for a in 0..3 {
            for side in 0..2 {
                let fcorners: Vec<usize> = (0..8).filter(|c| (c >> a) & 1 == side).collect();
                let fedges: Vec<usize> = (0..12)
                    .filter(|&e| {
                        let (c0, c1) = EDGE_CORNERS[e];
                        e / 4 != a && (c0 >> a) & 1 == side && (c1 >> a) & 1 == side
                    })
                    .collect();
                let cross_e: Vec<usize> = fedges.iter().copied().filter(|&e| crossing[e]).collect();
                let mut f = [0.0; 3];
                f[a] = if side == 1 { 1.0 } else { -1.0 };
                let mut pairs: Vec<(usize, usize, [f64; 3])> = Vec::new();
                if cross_e.len() == 2 {
                    let outs: Vec<[f64; 3]> = fcorners.iter().filter(|&&c| !inside(c)).map(|&c| corner_pos(c)).collect();
                    let ins: Vec<[f64; 3]> = fcorners.iter().filter(|&&c| inside(c)).map(|&c| corner_pos(c)).collect();
                    let n = sub3(mean3(&outs), mean3(&ins));
                    pairs.push((cross_e[0], cross_e[1], n));
                } else if cross_e.len() == 4 {
                    // Ambiguous face: join the inside corners, cut off each outside corner.
                    for &q in fcorners.iter().filter(|&&c| !inside(c)) {
                        let inc: Vec<usize> = cross_e
                            .iter()
                            .copied()
                            .filter(|&e| EDGE_CORNERS[e].0 == q || EDGE_CORNERS[e].1 == q)
                            .collect();
                        assert_eq!(inc.len(), 2, "ambiguous face pairing");
                        let m = mid3(edge_mid(inc[0]), edge_mid(inc[1]));
                        pairs.push((inc[0], inc[1], sub3(corner_pos(q), m)));
                    }
                } else {
                    assert!(cross_e.is_empty(), "odd crossings on a face");
                }
                for (e1, e2, n) in pairs {
                    let s = sub3(edge_mid(e2), edge_mid(e1));
                    let want = cross3(n, f);
                    let (from, to) = if dot3(s, want) > 0.0 { (e1, e2) } else { (e2, e1) };
                    assert_eq!(next[from], -1, "edge with two outgoing pairings");
                    next[from] = to as i8;
                }
            }
        }
        let mut seen = [false; 12];
        let mut cfg_polys: Vec<Vec<u8>> = Vec::new();
        for e in 0..12 {
            if !crossing[e] || seen[e] {
                continue;
            }
            let mut cyc = Vec::new();
            let mut cur = e;
            loop {
                seen[cur] = true;
                cyc.push(cur as u8);
                let n = next[cur];
                assert!(n >= 0, "open cycle in table");
                cur = n as usize;
                if cur == e {
                    break;
                }
            }
            cfg_polys.push(cyc);
        }
        polys.push(cfg_polys);
    }
    McTable { polys }
}

fn edge_mid(e: usize) -> [f64; 3] {
    let (a, b) = EDGE_CORNERS[e];
    mid3(corner_pos(a), corner_pos(b))
}

#[inline]
pub fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline]
pub fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
#[inline]
pub fn len3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}
#[inline]
fn mid3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5]
}
fn mean3(pts: &[[f64; 3]]) -> [f64; 3] {
    let mut s = [0.0; 3];
    for p in pts {
        s = add3(s, *p);
    }
    scale3(s, 1.0 / pts.len().max(1) as f64)
}

// ------------------------------------------------------------------ extraction

/// A triangle mesh in grid units with per-triangle source attributes.
#[derive(Debug, Clone, Default)]
pub struct GridMesh {
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub tri_part: Vec<u32>,
    pub tri_colour: Vec<u32>,
    /// An inside grid point next to each triangle (its solid component).
    pub tri_inside: Vec<[u32; 3]>,
}

/// Marching cubes over `bits`; `hit(axis, lower point, inside at upper end)` gives each crossing.
pub fn extract(bits: &BitGrid, hit: &dyn Fn(usize, [usize; 3], bool) -> EdgeHit) -> GridMesh {
    let table = mc_table();
    let (nx, ny, nz) = (bits.n[0], bits.n[1], bits.n[2]);
    let wpc = bits.wpc;
    let mut mesh = GridMesh::default();
    let mut edge_vert: HashMap<u64, u32> = HashMap::new();
    let mut active = vec![0u64; wpc];
    let mut tmp_up = vec![0u64; wpc];
    let mut anyc = vec![0u64; wpc];
    let mut allc = vec![0u64; wpc];
    let top_mask = if (nz - 1) % 64 == 0 { u64::MAX } else { (1u64 << ((nz - 1) % 64)) - 1 };
    let mut edge_attr: HashMap<u64, (u32, u32)> = HashMap::new();
    for i in 0..nx.saturating_sub(1) {
        for j in 0..ny.saturating_sub(1) {
            let c00 = bits.col(i, j);
            let c10 = bits.col(i + 1, j);
            let c01 = bits.col(i, j + 1);
            let c11 = bits.col(i + 1, j + 1);
            for w in 0..wpc {
                anyc[w] = c00[w] | c10[w] | c01[w] | c11[w];
                allc[w] = c00[w] & c10[w] & c01[w] & c11[w];
            }
            if anyc.iter().all(|&x| x == 0) {
                continue;
            }
            // Cell k spans grid points k and k + 1.
            for w in 0..wpc {
                let next = if w + 1 < wpc { anyc[w + 1] << 63 } else { 0 };
                tmp_up[w] = (anyc[w] >> 1) | next;
            }
            for w in 0..wpc {
                let next = if w + 1 < wpc { allc[w + 1] << 63 } else { 0 };
                let all_up = (allc[w] >> 1) | next;
                active[w] = (anyc[w] | tmp_up[w]) & !(allc[w] & all_up);
            }
            // Cells only up to nz - 2.
            let last_cell_word = (nz - 2) >> 6;
            for w in (last_cell_word + 1)..wpc {
                active[w] = 0;
            }
            if (nz - 1) % 64 != 0 {
                active[last_cell_word] &= top_mask;
            }
            for w in 0..wpc {
                let mut word = active[w];
                while word != 0 {
                    let b = word.trailing_zeros() as usize;
                    word &= word - 1;
                    let k = (w << 6) + b;
                    if k + 1 >= nz {
                        continue;
                    }
                    let mut config = 0usize;
                    for c in 0..8 {
                        let (dx, dy, dz) = (c & 1, (c >> 1) & 1, (c >> 2) & 1);
                        if bits.get(i + dx, j + dy, k + dz) {
                            config |= 1 << c;
                        }
                    }
                    for poly in &table.polys[config] {
                        let mut ids: Vec<u32> = Vec::with_capacity(poly.len());
                        let mut first_attr = (u32::MAX, u32::MAX);
                        let mut inside_pt = [0u32; 3];
                        for (pi, &e) in poly.iter().enumerate() {
                            let (axis, off) = edge_axis_offset(e as usize);
                            let p = [i + off[0], j + off[1], k + off[2]];
                            let key = ((((p[0] * ny + p[1]) * nz + p[2]) as u64) * 3) + axis as u64;
                            let lower_in = bits.get(p[0], p[1], p[2]);
                            let id = match edge_vert.get(&key) {
                                Some(&id) => id,
                                None => {
                                    let h = hit(axis, p, !lower_in);
                                    let t = h.t.clamp(0.02, 0.98);
                                    let mut pos = [p[0] as f64, p[1] as f64, p[2] as f64];
                                    pos[axis] += t;
                                    let id = mesh.verts.len() as u32;
                                    mesh.verts.push(pos);
                                    edge_vert.insert(key, id);
                                    edge_attr.insert(key, (h.part, h.colour));
                                    id
                                }
                            };
                            if pi == 0 {
                                first_attr = edge_attr.get(&key).copied().unwrap_or((u32::MAX, u32::MAX));
                                let mut q = p;
                                if !lower_in {
                                    q[axis] += 1;
                                }
                                inside_pt = [q[0] as u32, q[1] as u32, q[2] as u32];
                            }
                            ids.push(id);
                        }
                        emit_polygon(&mut mesh, &ids, first_attr, inside_pt);
                    }
                }
            }
        }
    }
    mesh
}

fn emit_polygon(mesh: &mut GridMesh, ids: &[u32], attr: (u32, u32), inside: [u32; 3]) {
    let push = |m: &mut GridMesh, t: [u32; 3]| {
        m.tris.push(t);
        m.tri_part.push(attr.0);
        m.tri_colour.push(attr.1);
        m.tri_inside.push(inside);
    };
    match ids.len() {
        3 => push(mesh, [ids[0], ids[1], ids[2]]),
        4 => {
            let p = |i: usize| mesh.verts[ids[i] as usize];
            let d02 = len3(sub3(p(0), p(2)));
            let d13 = len3(sub3(p(1), p(3)));
            if d02 <= d13 {
                push(mesh, [ids[0], ids[1], ids[2]]);
                push(mesh, [ids[0], ids[2], ids[3]]);
            } else {
                push(mesh, [ids[1], ids[2], ids[3]]);
                push(mesh, [ids[1], ids[3], ids[0]]);
            }
        }
        n if n >= 5 => {
            let mut c = [0.0; 3];
            for &id in ids {
                c = add3(c, mesh.verts[id as usize]);
            }
            c = scale3(c, 1.0 / n as f64);
            let cid = mesh.verts.len() as u32;
            mesh.verts.push(c);
            for q in 0..n {
                push(mesh, [cid, ids[q], ids[(q + 1) % n]]);
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ decimation

type Quadric = [f64; 10];

fn plane_quadric(n: [f64; 3], d: f64) -> Quadric {
    let (a, b, c) = (n[0], n[1], n[2]);
    [a * a, a * b, a * c, a * d, b * b, b * c, b * d, c * c, c * d, d * d]
}

#[inline]
fn q_add(x: &Quadric, y: &Quadric) -> Quadric {
    let mut o = [0.0; 10];
    for i in 0..10 {
        o[i] = x[i] + y[i];
    }
    o
}

#[inline]
fn q_eval(q: &Quadric, p: [f64; 3]) -> f64 {
    let (x, y, z) = (p[0], p[1], p[2]);
    q[0] * x * x + 2.0 * q[1] * x * y + 2.0 * q[2] * x * z + 2.0 * q[3] * x
        + q[4] * y * y
        + 2.0 * q[5] * y * z
        + 2.0 * q[6] * y
        + q[7] * z * z
        + 2.0 * q[8] * z
        + q[9]
}

fn q_min(q: &Quadric) -> Option<[f64; 3]> {
    let m = [[q[0], q[1], q[2]], [q[1], q[4], q[5]], [q[2], q[5], q[7]]];
    let b = [-q[3], -q[6], -q[8]];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let scale = (q[0] + q[4] + q[7]).abs().max(1e-30);
    if det.abs() < 1e-9 * scale * scale * scale {
        return None;
    }
    let inv = 1.0 / det;
    let x = (b[0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (b[1] * m[2][2] - m[1][2] * b[2])
        + m[0][2] * (b[1] * m[2][1] - m[1][1] * b[2]))
        * inv;
    let y = (m[0][0] * (b[1] * m[2][2] - m[1][2] * b[2]) - b[0] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * b[2] - b[1] * m[2][0]))
        * inv;
    let z = (m[0][0] * (m[1][1] * b[2] - b[1] * m[2][1]) - m[0][1] * (m[1][0] * b[2] - b[1] * m[2][0])
        + b[0] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]))
        * inv;
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some([x, y, z])
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy)]
struct Cand {
    cost: f64,
    u: u32,
    v: u32,
    ver_u: u32,
    ver_v: u32,
    pos: [f64; 3],
}

impl PartialEq for Cand {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Cand {}
impl PartialOrd for Cand {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cand {
    fn cmp(&self, o: &Self) -> Ordering {
        // Min-heap on cost; ties by vertex ids for determinism.
        o.cost
            .partial_cmp(&self.cost)
            .unwrap_or(Ordering::Equal)
            .then_with(|| o.u.cmp(&self.u))
            .then_with(|| o.v.cmp(&self.v))
    }
}

/// Result of decimation: survivors keep the index of the triangle they were (`src`).
pub struct Decimated {
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub src: Vec<u32>,
    /// The input vertex each output vertex is (it may have moved).
    pub vsrc: Vec<u32>,
}

#[inline]
fn tri_normal_raw(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    cross3(sub3(b, a), sub3(c, a))
}

fn quality(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let n = len3(tri_normal_raw(a, b, c));
    let l = dot3(sub3(b, a), sub3(b, a)) + dot3(sub3(c, b), sub3(c, b)) + dot3(sub3(a, c), sub3(a, c));
    if l <= 0.0 {
        0.0
    } else {
        // 4 sqrt(3) area / sum of squared edges: 1 for an equilateral triangle.
        2.0 * 3f64.sqrt() * n / l
    }
}

/// Collapse edges of a closed manifold mesh while the quadric error stays within `tol` (grid
/// units). `seam_attr` marks colour regions whose borders must stay where they are.
pub fn decimate(verts: &[[f64; 3]], tris: &[[u32; 3]], seam_attr: &[u32], tol: f64) -> Decimated {
    decimate_locked(verts, tris, seam_attr, tol, &[])
}

/// `decimate` over slabs along x in parallel (each slab's border vertices stay where they are),
/// then once more over the whole mesh to reduce along the slab borders. Slabs are fixed by the
/// mesh alone, so the result does not depend on how threads run.
pub fn decimate_parallel(verts: &[[f64; 3]], tris: &[[u32; 3]], seam_attr: &[u32], tol: f64, slabs: usize) -> Decimated {
    if slabs <= 1 || tris.len() < 20_000 {
        return decimate(verts, tris, seam_attr, tol);
    }
    let cx: Vec<f64> = tris
        .iter()
        .map(|t| (verts[t[0] as usize][0] + verts[t[1] as usize][0] + verts[t[2] as usize][0]) / 3.0)
        .collect();
    let lo = cx.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = cx.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (hi - lo).max(1e-12);
    let block: Vec<usize> = cx.iter().map(|x| (((x - lo) / span * slabs as f64) as usize).min(slabs - 1)).collect();
    let mut owner = vec![u32::MAX; verts.len()];
    let mut shared = vec![false; verts.len()];
    for (ti, t) in tris.iter().enumerate() {
        for &v in t {
            let o = &mut owner[v as usize];
            if *o == u32::MAX {
                *o = block[ti] as u32;
            } else if *o != block[ti] as u32 {
                shared[v as usize] = true;
            }
        }
    }
    // Slice 29d: the same slabs (so the same result) on at most MW_PRINT_THREADS at once.
    let results: Vec<(Vec<u32>, Decimated)> = crate::print_threads::jobs(slabs, |b| {
                let (block, shared) = (&block, &shared);
                {
                    let mut local_of: HashMap<u32, u32> = HashMap::new();
                    let mut global: Vec<u32> = Vec::new();
                    let mut lv: Vec<[f64; 3]> = Vec::new();
                    let mut lt: Vec<[u32; 3]> = Vec::new();
                    let mut ls: Vec<u32> = Vec::new();
                    let mut src: Vec<u32> = Vec::new();
                    for (ti, t) in tris.iter().enumerate() {
                        if block[ti] != b {
                            continue;
                        }
                        let mut nt = [0u32; 3];
                        for k in 0..3 {
                            let g = t[k];
                            nt[k] = *local_of.entry(g).or_insert_with(|| {
                                global.push(g);
                                lv.push(verts[g as usize]);
                                (lv.len() - 1) as u32
                            });
                        }
                        lt.push(nt);
                        ls.push(seam_attr[ti]);
                        src.push(ti as u32);
                    }
                    let locked: Vec<bool> = global.iter().map(|&g| shared[g as usize]).collect();
                    let mut d = decimate_locked(&lv, &lt, &ls, tol, &locked);
                    // Back to global triangle numbers; vertices as (global id or new).
                    for s in d.src.iter_mut() {
                        *s = src[*s as usize];
                    }
                    // Each output vertex's global id when it is a locked (shared) one.
                    let out_global: Vec<u32> = d
                        .vsrc
                        .iter()
                        .map(|&li| if locked[li as usize] { global[li as usize] } else { u32::MAX })
                        .collect();
                    (out_global, d)
                }
    });
    // Join the slabs: locked vertices by their global id, the rest as new vertices.
    let mut verts2: Vec<[f64; 3]> = Vec::new();
    let mut tris2: Vec<[u32; 3]> = Vec::new();
    let mut src2: Vec<u32> = Vec::new();
    let mut global_new: HashMap<u32, u32> = HashMap::new();
    for (out_global, d) in &results {
        let mut map = vec![0u32; d.verts.len()];
        for (oi, p) in d.verts.iter().enumerate() {
            let g = out_global[oi];
            map[oi] = if g != u32::MAX {
                *global_new.entry(g).or_insert_with(|| {
                    verts2.push(*p);
                    (verts2.len() - 1) as u32
                })
            } else {
                verts2.push(*p);
                (verts2.len() - 1) as u32
            };
        }
        for (ti, t) in d.tris.iter().enumerate() {
            tris2.push([map[t[0] as usize], map[t[1] as usize], map[t[2] as usize]]);
            src2.push(d.src[ti]);
        }
    }
    let seam2: Vec<u32> = src2.iter().map(|&s| seam_attr[s as usize]).collect();
    let mut fin = decimate(&verts2, &tris2, &seam2, tol);
    for s in fin.src.iter_mut() {
        *s = src2[*s as usize];
    }
    fin
}

/// `decimate` where `locked` vertices (if given) take part in no collapse.
pub fn decimate_locked(verts: &[[f64; 3]], tris: &[[u32; 3]], seam_attr: &[u32], tol: f64, locked: &[bool]) -> Decimated {
    let nv = verts.len();
    let mut pos: Vec<[f64; 3]> = verts.to_vec();
    let mut t: Vec<[u32; 3]> = tris.to_vec();
    let mut t_alive = vec![true; t.len()];
    let mut vt: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for (ti, tr) in t.iter().enumerate() {
        for &v in tr {
            vt[v as usize].push(ti as u32);
        }
    }
    let mut q: Vec<Quadric> = vec![[0.0; 10]; nv];
    for tr in &t {
        let (a, b, c) = (pos[tr[0] as usize], pos[tr[1] as usize], pos[tr[2] as usize]);
        let n = tri_normal_raw(a, b, c);
        let l = len3(n);
        if l <= 1e-12 {
            continue;
        }
        let n = scale3(n, 1.0 / l);
        let pq = plane_quadric(n, -dot3(n, a));
        for &v in tr {
            q[v as usize] = q_add(&q[v as usize], &pq);
        }
    }
    // 0 free, 1 on a colour border, 2 where three or more colours meet.
    let mut class = vec![0u8; nv];
    for v in 0..nv {
        let mut attrs: Vec<u32> = vt[v].iter().map(|&ti| seam_attr[ti as usize]).collect();
        attrs.sort_unstable();
        attrs.dedup();
        class[v] = match attrs.len() {
            0 | 1 => 0,
            2 => 1,
            _ => 2,
        };
        if locked.get(v).copied().unwrap_or(false) {
            class[v] = 9;
        }
    }
    let mut v_alive = vec![true; nv];
    let mut ver = vec![0u32; nv];
    let tol2 = tol * tol;

    let neighbours = |vt: &Vec<Vec<u32>>, t: &Vec<[u32; 3]>, t_alive: &Vec<bool>, v: u32, out: &mut Vec<u32>| {
        out.clear();
        for &ti in &vt[v as usize] {
            if !t_alive[ti as usize] {
                continue;
            }
            for &w in &t[ti as usize] {
                if w != v && !out.contains(&w) {
                    out.push(w);
                }
            }
        }
    };

    let is_seam_edge = |vt: &Vec<Vec<u32>>, t: &Vec<[u32; 3]>, t_alive: &Vec<bool>, u: u32, v: u32| -> bool {
        let mut attrs: Vec<u32> = Vec::with_capacity(2);
        for &ti in &vt[u as usize] {
            if t_alive[ti as usize] && t[ti as usize].contains(&v) {
                attrs.push(seam_attr[ti as usize]);
            }
        }
        attrs.len() == 2 && attrs[0] != attrs[1]
    };

    let evaluate = |pos: &Vec<[f64; 3]>,
                    q: &Vec<Quadric>,
                    class: &Vec<u8>,
                    ver: &Vec<u32>,
                    vt: &Vec<Vec<u32>>,
                    t: &Vec<[u32; 3]>,
                    t_alive: &Vec<bool>,
                    u: u32,
                    v: u32|
     -> Option<Cand> {
        let (cu, cv) = (class[u as usize], class[v as usize]);
        if cu == 9 || cv == 9 {
            return None;
        }
        let qs = q_add(&q[u as usize], &q[v as usize]);
        let pu = pos[u as usize];
        let pv = pos[v as usize];
        let mut options: Vec<[f64; 3]> = Vec::with_capacity(3);
        if cu == 0 && cv == 0 {
            let mid = scale3(add3(pu, pv), 0.5);
            let elen = len3(sub3(pu, pv));
            if let Some(p) = q_min(&qs) {
                if len3(sub3(p, mid)) <= elen.max(0.5) {
                    options.push(p);
                }
            }
            options.push(pu);
            options.push(pv);
            options.push(mid);
        } else if cu > 0 && cv == 0 {
            options.push(pu);
        } else if cv > 0 && cu == 0 {
            options.push(pv);
        } else {
            if !is_seam_edge(vt, t, t_alive, u, v) {
                return None;
            }
            if cu == 2 && cv == 2 {
                return None;
            }
            if cu == 2 {
                options.push(pu);
            } else if cv == 2 {
                options.push(pv);
            } else {
                options.push(pu);
                options.push(pv);
            }
        }
        let mut best: Option<([f64; 3], f64)> = None;
        for p in options {
            let c = q_eval(&qs, p).max(0.0);
            if best.map(|(_, bc)| c < bc).unwrap_or(true) {
                best = Some((p, c));
            }
        }
        let (p, c) = best?;
        if c > tol2 {
            return None;
        }
        let el2 = dot3(sub3(pu, pv), sub3(pu, pv));
        Some(Cand {
            cost: c + 1e-9 * el2,
            u,
            v,
            ver_u: ver[u as usize],
            ver_v: ver[v as usize],
            pos: p,
        })
    };

    let mut heap: BinaryHeap<Cand> = BinaryHeap::new();
    for (ti, tr) in t.iter().enumerate() {
        let _ = ti;
        for e in 0..3 {
            let a = tr[e];
            let b = tr[(e + 1) % 3];
            if a < b {
                if let Some(c) = evaluate(&pos, &q, &class, &ver, &vt, &t, &t_alive, a, b) {
                    heap.push(c);
                }
            }
        }
    }

    let mut nu: Vec<u32> = Vec::with_capacity(16);
    let mut nvv: Vec<u32> = Vec::with_capacity(16);
    while let Some(cand) = heap.pop() {
        let (u, v) = (cand.u, cand.v);
        if !v_alive[u as usize] || !v_alive[v as usize] {
            continue;
        }
        if ver[u as usize] != cand.ver_u || ver[v as usize] != cand.ver_v {
            continue;
        }
        // Triangles on the edge.
        let mut shared: [u32; 2] = [u32::MAX; 2];
        let mut ns = 0usize;
        let mut opp: [u32; 2] = [u32::MAX; 2];
        for &ti in &vt[u as usize] {
            if !t_alive[ti as usize] {
                continue;
            }
            let tr = t[ti as usize];
            if tr.contains(&v) {
                if ns < 2 {
                    shared[ns] = ti;
                    opp[ns] = *tr.iter().find(|&&w| w != u && w != v).unwrap_or(&u32::MAX);
                }
                ns += 1;
            }
        }
        if ns != 2 {
            continue;
        }
        neighbours(&vt, &t, &t_alive, u, &mut nu);
        neighbours(&vt, &t, &t_alive, v, &mut nvv);
        if nu.len() <= 3 || nvv.len() <= 3 {
            continue;
        }
        let mut link_ok = true;
        let mut common = 0;
        for &w in &nu {
            if nvv.contains(&w) {
                if w != opp[0] && w != opp[1] {
                    link_ok = false;
                    break;
                }
                common += 1;
            }
        }
        if !link_ok || common != 2 {
            continue;
        }
        // Flip and shape guard on every surviving triangle around u and v.
        let p = cand.pos;
        let mut ok = true;
        for &x in &[u, v] {
            for &ti in &vt[x as usize] {
                if !t_alive[ti as usize] || ti == shared[0] || ti == shared[1] {
                    continue;
                }
                let tr = t[ti as usize];
                let old = [pos[tr[0] as usize], pos[tr[1] as usize], pos[tr[2] as usize]];
                let mut new = old;
                for k in 0..3 {
                    if tr[k] == u || tr[k] == v {
                        new[k] = p;
                    }
                }
                let no = tri_normal_raw(old[0], old[1], old[2]);
                let nn = tri_normal_raw(new[0], new[1], new[2]);
                let lo = len3(no);
                let ln = len3(nn);
                if ln <= 1e-10 {
                    ok = false;
                    break;
                }
                if lo > 1e-12 && dot3(no, nn) < 0.4 * lo * ln {
                    ok = false;
                    break;
                }
                let qn = quality(new[0], new[1], new[2]);
                if qn < 0.05 && qn < quality(old[0], old[1], old[2]) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
        }
        if !ok {
            continue;
        }
        // Collapse v into u at p.
        t_alive[shared[0] as usize] = false;
        t_alive[shared[1] as usize] = false;
        let moved = std::mem::take(&mut vt[v as usize]);
        for ti in moved {
            if !t_alive[ti as usize] {
                continue;
            }
            for k in 0..3 {
                if t[ti as usize][k] == v {
                    t[ti as usize][k] = u;
                }
            }
            vt[u as usize].push(ti);
        }
        vt[u as usize].retain(|&ti| t_alive[ti as usize]);
        vt[u as usize].sort_unstable();
        vt[u as usize].dedup();
        pos[u as usize] = p;
        q[u as usize] = q_add(&q[u as usize], &q[v as usize]);
        class[u as usize] = class[u as usize].max(class[v as usize]);
        v_alive[v as usize] = false;
        ver[u as usize] = ver[u as usize].wrapping_add(1);
        ver[v as usize] = ver[v as usize].wrapping_add(1);
        neighbours(&vt, &t, &t_alive, u, &mut nu);
        let ring = nu.clone();
        for w in ring {
            let (a, b) = if u < w { (u, w) } else { (w, u) };
            if let Some(c) = evaluate(&pos, &q, &class, &ver, &vt, &t, &t_alive, a, b) {
                heap.push(c);
            }
        }
    }

    // Compact.
    let mut remap = vec![u32::MAX; nv];
    let mut out_v = Vec::new();
    let mut out_t = Vec::new();
    let mut src = Vec::new();
    let mut vsrc = Vec::new();
    for (ti, tr) in t.iter().enumerate() {
        if !t_alive[ti] {
            continue;
        }
        let mut nt = [0u32; 3];
        for k in 0..3 {
            let v = tr[k] as usize;
            if remap[v] == u32::MAX {
                remap[v] = out_v.len() as u32;
                out_v.push(pos[v]);
                vsrc.push(v as u32);
            }
            nt[k] = remap[v];
        }
        out_t.push(nt);
        src.push(ti as u32);
    }
    Decimated {
        verts: out_v,
        tris: out_t,
        src,
        vsrc,
    }
}
