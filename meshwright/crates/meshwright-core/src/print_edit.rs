//! Slice 29b (print shop): changes made to a printed object's grid after its parts are unioned,
//! each with a signed distance at the grid points it touches so the surface lands between grid
//! points where the distance says (not at the middle of a cell):
//!
//! - **Fits** (`mw.fit`): part `a` loses every point closer to part `b` than the offer's clearance.
//! - **Relief** (painted detail): a part's surface moves out (or in) by the height the bake's
//!   normal map stands for, or by a text decal's ink times the text relief.
//!
//! Holes true to size are cut by the ray cast itself (a closed cylinder subtracted, so their walls
//! are exact); `hole_cylinder` makes it and `measure_hole` reads the result back.

use std::collections::HashMap;

use crate::print_grid::{BitGrid, Grid};
use crate::print_solid::{cross3, dot3, len3, sub3};

/// Whether a part (by its name and scene path `a/b/name`) is one of `want` (part or group names).
pub fn name_matches(name: &str, path: &str, want: &[String]) -> bool {
    want.iter().any(|w| w == name || path.split('/').any(|seg| seg == w))
}

/// A grid point's key: `(i * ny + j) * nz + k`.
#[inline]
pub fn key(n: [usize; 3], i: usize, j: usize, k: usize) -> u64 {
    ((i * n[1] + j) * n[2] + k) as u64
}

/// Signed distances an edit left at grid points: `(distance, positive outside; edit id, part)`.
/// A fit's distance bounds the solid it cuts (the surface is the nearer of the part's own and the
/// cut's); a relief's replaces the part's surface.
#[derive(Default)]
pub struct EditMap {
    pub sd: HashMap<u64, (f32, u32, u32)>,
    /// Per edit id: true for relief (replaces), false for a fit (cuts).
    pub replaces: Vec<bool>,
}

impl EditMap {
    /// Where the edit's surface crosses edge `p -> q` (fraction from `p`), the part it belongs to,
    /// and whether it replaces the part's own surface; when both ends hold a distance from the same
    /// edit with opposite signs.
    pub fn crossing(&self, kp: u64, kq: u64) -> Option<(f64, u32, bool)> {
        let a = self.sd.get(&kp)?;
        let b = self.sd.get(&kq)?;
        if a.1 != b.1 || (a.0 > 0.0) == (b.0 > 0.0) {
            return None;
        }
        let t = (a.0 as f64 / (a.0 as f64 - b.0 as f64)).clamp(0.02, 0.98);
        Some((t, a.2, self.replaces.get(a.1 as usize).copied().unwrap_or(true)))
    }

    pub fn new_edit(&mut self, replaces: bool) -> u32 {
        self.replaces.push(replaces);
        (self.replaces.len() - 1) as u32
    }
}

// ---------------------------------------------------------------------------------------------
// Closest points
// ---------------------------------------------------------------------------------------------

/// Closest point on triangle `t` to `p` (Ericson, Real-Time Collision Detection 5.1.5), with
/// barycentric weights.
pub fn closest_on_tri(p: [f64; 3], t: &[[f64; 3]; 3]) -> ([f64; 3], [f64; 3]) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return ([a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v], [1.0 - v, v, 0.0]);
    }
    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return ([a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w], [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub3(c, b);
        return ([b[0] + bc[0] * w, b[1] + bc[1] * w, b[2] + bc[2] * w], [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (
        [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w],
        [1.0 - v - w, v, w],
    )
}

struct Node {
    lo: [f64; 3],
    hi: [f64; 3],
    start: u32,
    count: u32,
}

/// A bounding volume tree over triangles for nearest-point queries.
pub struct ClosestBvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
    pub tris: Vec<[[f64; 3]; 3]>,
    pub tag: Vec<u32>,
}

pub struct Nearest {
    pub dist: f64,
    pub tri: u32,
    pub point: [f64; 3],
    pub bary: [f64; 3],
}

impl ClosestBvh {
    pub fn new(tris: Vec<[[f64; 3]; 3]>, tag: Vec<u32>) -> Self {
        let n = tris.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        let cent: Vec<[f64; 3]> = tris
            .iter()
            .map(|t| [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0, (t[0][2] + t[1][2] + t[2][2]) / 3.0])
            .collect();
        let mut nodes = vec![Node { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: n as u32 }];
        let mut stack = vec![(0usize, 0usize, n)];
        while let Some((ni, s, e)) = stack.pop() {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            let mut clo = [f64::INFINITY; 3];
            let mut chi = [f64::NEG_INFINITY; 3];
            for &ti in &order[s..e] {
                for p in &tris[ti as usize] {
                    for a in 0..3 {
                        lo[a] = lo[a].min(p[a]);
                        hi[a] = hi[a].max(p[a]);
                    }
                }
                let c = cent[ti as usize];
                for a in 0..3 {
                    clo[a] = clo[a].min(c[a]);
                    chi[a] = chi[a].max(c[a]);
                }
            }
            nodes[ni].lo = lo;
            nodes[ni].hi = hi;
            if e - s <= 4 {
                nodes[ni].start = s as u32;
                nodes[ni].count = (e - s) as u32;
                continue;
            }
            let ext = sub3(chi, clo);
            let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] { 0 } else if ext[1] >= ext[2] { 1 } else { 2 };
            let mid = (s + e) / 2;
            order[s..e].select_nth_unstable_by(mid - s, |a, b| {
                cent[*a as usize][axis].partial_cmp(&cent[*b as usize][axis]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(b))
            });
            let l = nodes.len();
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0 });
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0 });
            nodes[ni].start = l as u32;
            nodes[ni].count = 0;
            stack.push((l, s, mid));
            stack.push((l + 1, mid, e));
        }
        Self { nodes, order, tris, tag }
    }

    fn box_d2(n: &Node, p: [f64; 3]) -> f64 {
        let mut d2 = 0.0;
        for a in 0..3 {
            let d = if p[a] < n.lo[a] { n.lo[a] - p[a] } else if p[a] > n.hi[a] { p[a] - n.hi[a] } else { 0.0 };
            d2 += d * d;
        }
        d2
    }

    /// The nearest triangle within `max_d` (ties: the lower index).
    pub fn nearest(&self, p: [f64; 3], max_d: f64) -> Option<Nearest> {
        self.nearest_skipping(p, max_d, u32::MAX)
    }

    /// As `nearest`, leaving out triangles tagged `skip`.
    pub fn nearest_skipping(&self, p: [f64; 3], max_d: f64, skip: u32) -> Option<Nearest> {
        if self.tris.is_empty() {
            return None;
        }
        let mut best_d2 = max_d * max_d;
        let mut best: Option<(u32, [f64; 3], [f64; 3])> = None;
        let mut stack: Vec<u32> = Vec::with_capacity(64);
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni as usize];
            if Self::box_d2(n, p) > best_d2 {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    if skip != u32::MAX && self.tag[ti as usize] == skip {
                        continue;
                    }
                    let (q, bary) = closest_on_tri(p, &self.tris[ti as usize]);
                    let d = sub3(p, q);
                    let d2 = dot3(d, d);
                    if d2 < best_d2 || (d2 == best_d2 && best.map(|b| ti < b.0).unwrap_or(false)) {
                        best_d2 = d2;
                        best = Some((ti, q, bary));
                    }
                }
            } else {
                let (l, r) = (n.start, n.start + 1);
                let (dl, dr) = (Self::box_d2(&self.nodes[l as usize], p), Self::box_d2(&self.nodes[r as usize], p));
                if dl < dr {
                    stack.push(r);
                    stack.push(l);
                } else {
                    stack.push(l);
                    stack.push(r);
                }
            }
        }
        best.map(|(tri, point, bary)| Nearest { dist: best_d2.sqrt(), tri, point, bary })
    }
}

/// Run `f` over `0..n` on all cores, results in order.
pub fn par_map<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    let threads = crate::print_threads::threads(16);
    if n < 256 || threads == 1 {
        return (0..n).map(&f).collect();
    }
    let chunk = n.div_ceil(threads);
    let f = &f;
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    let lo = t * chunk;
                    let hi = ((t + 1) * chunk).min(n);
                    (lo..hi).map(f).collect::<Vec<T>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().expect("print edit thread")).collect()
    })
}

// ---------------------------------------------------------------------------------------------
// Fits
// ---------------------------------------------------------------------------------------------

/// What a fit cut.
pub struct FitCut {
    pub removed_points: usize,
}

/// Cut part `a` back from part `b` by `clearance`: every grid point inside the object, not inside
/// `rest` (the object's other parts), and closer to `b` than `clearance` (or inside `b`) goes. `b_in`:
/// `b`'s inside bits on this grid; `b_bvh`: its surface.
#[allow(clippy::too_many_arguments)]
pub fn carve_fit(
    bits: &mut BitGrid,
    grid: &Grid,
    rest: Option<&BitGrid>,
    b_in: &BitGrid,
    b_bvh: &ClosestBvh,
    clearance: f64,
    edit_id: u32,
    part: u32,
    map: &mut EditMap,
) -> FitCut {
    let h = grid.h;
    let band = clearance + 1.5 * h;
    let near = b_in.ball(false, (band / h).ceil().max(1.0));
    let n = grid.n;
    // Candidate points: near b and not another part's. Points outside the object get a distance
    // too, so an edge from outside into `a` can put its surface at the clearance even where no
    // grid point lies within it.
    let mut cand: Vec<(usize, usize, usize)> = Vec::new();
    for i in 0..n[0] {
        for j in 0..n[1] {
            for k in 0..n[2] {
                if near.get(i, j, k) && !rest.map(|r| r.get(i, j, k)).unwrap_or(false) {
                    cand.push((i, j, k));
                }
            }
        }
    }
    let vals: Vec<Option<f64>> = par_map(cand.len(), |ci| {
        let (i, j, k) = cand[ci];
        let p = grid.to_world([i as f64, j as f64, k as f64]);
        let inside_b = b_in.get(i, j, k);
        match b_bvh.nearest(p, band + h) {
            Some(nr) => Some(if inside_b { -nr.dist } else { nr.dist } - clearance),
            None if inside_b => Some(-clearance - band),
            None => None,
        }
    });
    let mut removed = 0;
    for (ci, v) in vals.into_iter().enumerate() {
        let Some(f) = v else { continue };
        let (i, j, k) = cand[ci];
        if f < 0.0 && bits.get(i, j, k) {
            bits.set(i, j, k, false);
            removed += 1;
        }
        map.sd.insert(key(n, i, j, k), ((-f) as f32, edit_id, part));
    }
    FitCut { removed_points: removed }
}

// ---------------------------------------------------------------------------------------------
// Relief
// ---------------------------------------------------------------------------------------------

/// Move part `part`'s surface by `relief(nearest point, triangle, barycentric)` (print units,
/// out when positive) wherever the part's surface is the nearest of all (`all`, tagged by part).
/// `own`: the part's triangles (to find the grid points near it). Returns points added and
/// removed.
#[allow(clippy::too_many_arguments)]
pub fn apply_relief(
    bits: &mut BitGrid,
    grid: &Grid,
    own: &[[[f64; 3]; 3]],
    all: &ClosestBvh,
    part: u32,
    max_relief: f64,
    relief: &(dyn Fn([f64; 3], u32, [f64; 3]) -> f64 + Sync),
    edit_id: u32,
    map: &mut EditMap,
    holes: &[([f64; 3], [f64; 3], f64, f64, f64)],
) -> (usize, usize) {
    let h = grid.h;
    let band = max_relief.abs() + 1.5 * h;
    // Slice 29c: holes true to size stay as cut. Grid points within a hole's radius plus a cell
    // and a half (and the relief's depth) are left alone and keep no distance, so the bore is the
    // cut cylinder and no relief grows back into it. `holes`: (centre, unit axis, t0, t1, radius).
    let in_hole = |p: [f64; 3]| -> bool {
        holes.iter().any(|(c, ax, t0, t1, r)| {
            let d = sub3(p, *c);
            let t = dot3(d, *ax);
            if t < *t0 - band || t > *t1 + band {
                return false;
            }
            let q = [d[0] - ax[0] * t, d[1] - ax[1] * t, d[2] - ax[2] * t];
            len3(q) < *r + band
        })
    };
    let n = grid.n;
    // Grid points within `band` of the part's triangles' boxes.
    let mut cand: Vec<u64> = Vec::new();
    for t in own {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in t {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a] - band);
                hi[a] = hi[a].max(p[a] + band);
            }
        }
        let g0 = grid.to_grid(lo);
        let g1 = grid.to_grid(hi);
        let r = |a: usize| -> (usize, usize) {
            let a0 = g0[a].ceil().max(0.0) as usize;
            let a1 = (g1[a].floor().max(-1.0) as i64).min(n[a] as i64 - 1);
            (a0, if a1 < 0 { 0 } else { a1 as usize + 1 })
        };
        let (i0, i1) = r(0);
        let (j0, j1) = r(1);
        let (k0, k1) = r(2);
        for i in i0..i1 {
            for j in j0..j1 {
                for k in k0..k1 {
                    cand.push(key(n, i, j, k));
                }
            }
        }
    }
    cand.sort_unstable();
    cand.dedup();
    let unkey = |kk: u64| -> (usize, usize, usize) {
        let kk = kk as usize;
        let k = kk % n[2];
        let ij = kk / n[2];
        (ij / n[1], ij % n[1], k)
    };
    let pre = &*bits;
    let vals: Vec<Option<(f64, bool)>> = par_map(cand.len(), |ci| {
        let (i, j, k) = unkey(cand[ci]);
        let p = grid.to_world([i as f64, j as f64, k as f64]);
        if !holes.is_empty() && in_hole(p) {
            return None;
        }
        let nr = all.nearest(p, band)?;
        if all.tag[nr.tri as usize] != part {
            return None;
        }
        let t = &all.tris[nr.tri as usize];
        let nn = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
        let face_out = dot3(sub3(p, nr.point), nn) >= 0.0;
        let inside = pre.get(i, j, k);
        let s = if inside { -nr.dist } else { nr.dist };
        // Fade the relief out where the part meets another (no step where the nearest surface
        // changes from one part to the other).
        let fade = (3.0 * h).max(2.0 * max_relief.abs());
        let w = all.nearest_skipping(nr.point, fade, part).map(|o| (o.dist / fade).clamp(0.0, 1.0)).unwrap_or(1.0);
        let r = if w > 0.0 { relief(nr.point, nr.tri, nr.bary) * w } else { 0.0 };
        Some((s - r, face_out))
    });
    let (mut added, mut removed) = (0, 0);
    for (ci, v) in vals.into_iter().enumerate() {
        let Some((sd, face_out)) = v else { continue };
        let (i, j, k) = unkey(cand[ci]);
        let inside = bits.get(i, j, k);
        if inside && sd >= 0.0 && !face_out {
            bits.set(i, j, k, false);
            removed += 1;
        } else if !inside && sd < 0.0 {
            bits.set(i, j, k, true);
            added += 1;
        } else if inside && sd >= 0.0 {
            // Inside another part (outside this one): leave it, and leave no distance.
            continue;
        }
        map.sd.insert(key(n, i, j, k), (sd as f32, edit_id, part));
    }
    (added, removed)
}

// ---------------------------------------------------------------------------------------------
// Holes
// ---------------------------------------------------------------------------------------------

/// A closed cylinder (outward faces) from `c + axis * t0` to `c + axis * t1`, radius `r`, with
/// enough sides that its chords stay within `tol` of the circle.
pub fn hole_cylinder(c: [f64; 3], axis: [f64; 3], r: f64, t0: f64, t1: f64, tol: f64) -> Vec<[[f64; 3]; 3]> {
    let ax = {
        let l = len3(axis).max(1e-300);
        [axis[0] / l, axis[1] / l, axis[2] / l]
    };
    let helper = if ax[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = {
        let v = cross3(ax, helper);
        let l = len3(v);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let v = cross3(ax, u);
    let ratio = (1.0 - (tol / r).min(1.0)).clamp(-1.0, 1.0);
    let sides = ((std::f64::consts::PI / ratio.acos().max(1e-6)).ceil() as usize).clamp(24, 512);
    // Chords cut inside the circle; widen so the polygon's area matches the circle's.
    let a = std::f64::consts::TAU / sides as f64;
    let r = r * (a / a.sin()).sqrt();
    let at = |t: f64, k: usize| -> [f64; 3] {
        let ang = a * k as f64;
        let (s, co) = ang.sin_cos();
        [
            c[0] + ax[0] * t + (u[0] * co + v[0] * s) * r,
            c[1] + ax[1] * t + (u[1] * co + v[1] * s) * r,
            c[2] + ax[2] * t + (u[2] * co + v[2] * s) * r,
        ]
    };
    let c0 = [c[0] + ax[0] * t0, c[1] + ax[1] * t0, c[2] + ax[2] * t0];
    let c1 = [c[0] + ax[0] * t1, c[1] + ax[1] * t1, c[2] + ax[2] * t1];
    let mut out = Vec::with_capacity(sides * 4);
    for k in 0..sides {
        let k1 = (k + 1) % sides;
        let (b0, b1, u0, u1) = (at(t0, k), at(t0, k1), at(t1, k), at(t1, k1));
        out.push([b0, b1, u1]);
        out.push([b0, u1, u0]);
        out.push([c1, u0, u1]);
        out.push([c0, b1, b0]);
    }
    out
}

/// The hole's measured diameter: rays from points along its axis (between `t0` and `t1`) outward
/// in 24 directions to the nearest face of the finished solid; twice their mean length, over the
/// rays that hit within `max_r`.
pub fn measure_hole(bvh: &crate::print_checks::Bvh, c: [f64; 3], axis: [f64; 3], t0: f64, t1: f64, max_r: f64) -> Option<f64> {
    let ax = {
        let l = len3(axis).max(1e-300);
        [axis[0] / l, axis[1] / l, axis[2] / l]
    };
    let helper = if ax[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = {
        let v = cross3(ax, helper);
        let l = len3(v);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let v = cross3(ax, u);
    let mut sum = 0.0;
    let mut n = 0usize;
    for s in 1..4 {
        let t = t0 + (t1 - t0) * s as f64 / 4.0;
        let o = [c[0] + ax[0] * t, c[1] + ax[1] * t, c[2] + ax[2] * t];
        for k in 0..24 {
            let a = std::f64::consts::TAU * (k as f64 + 0.5) / 24.0;
            let (sn, co) = a.sin_cos();
            let d = [u[0] * co + v[0] * sn, u[1] * co + v[1] * sn, u[2] * co + v[2] * sn];
            if let Some((hit, _)) = bvh.ray(o, d, 0.0, max_r, u32::MAX, u32::MAX) {
                sum += hit;
                n += 1;
            }
        }
    }
    if n < 24 {
        return None;
    }
    Some(2.0 * sum / n as f64)
}
