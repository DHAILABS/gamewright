//! Slice 23c: a cliff ends at its tile's walls.
//!
//! A cliff whose path starts or ends outside the tile used to run on past the slab (a metre out,
//! with no warning), and `taper=False`'s flat end stood a little proud of the slab's wall. The
//! cliff's body is now cut by each of the tile's four walls it crosses, a hair inside the wall
//! (so the cut face does not lie on the slab's own side), and the cut is closed with a flat face
//! in the wall's plane.

use crate::math::Vec3;
use crate::scene::{ChipRole, Triangle};
use crate::uv::box_project_tri;

/// The cut lies this far inside the tile's wall.
pub const CLIP_INSET_M: f64 = 0.0005;

fn mk(v: [Vec3; 3]) -> Option<Triangle> {
    let raw = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    let len = raw.length();
    if len < 1e-12 {
        return None;
    }
    let n = raw.scale(1.0 / len);
    Some(Triangle {
        v,
        normal: n,
        v_normals: [n, n, n],
        color_idx: 0,
        vertex_colors: None,
        uv: box_project_tri(v, n),
        texture_idx: None,
        chip_role: ChipRole::None,
    })
}

/// One wall: keep points with `axis·p <= limit` (axis is ±X or ±Z).
#[derive(Clone, Copy)]
struct Wall {
    axis: Vec3,
    limit: f64,
}

impl Wall {
    /// Signed distance past the wall; points on it (within a nanometre, as a cut already made
    /// leaves them) count as inside, so cutting twice changes nothing.
    fn d(&self, p: Vec3) -> f64 {
        p.dot(self.axis) - self.limit - 1e-9
    }
}

fn clip_wall(tris: Vec<Triangle>, wall: Wall) -> Vec<Triangle> {
    if !tris.iter().any(|t| t.v.iter().any(|&p| wall.d(p) > 0.0)) {
        return tris;
    }
    let mut out: Vec<Triangle> = Vec::with_capacity(tris.len());
    let mut cut: Vec<(Vec3, Vec3)> = Vec::new();
    for t in tris {
        let d = t.v.map(|p| wall.d(p));
        if d.iter().all(|&x| x <= 0.0) {
            out.push(t);
            continue;
        }
        if d.iter().all(|&x| x >= 0.0) {
            continue;
        }
        // Sutherland-Hodgman on one triangle; remember the segment on the wall, directed as the
        // cap must run along it (from where the kept edge comes back in to where it went out).
        let mut poly: Vec<Vec3> = Vec::with_capacity(4);
        let (mut exit, mut entry) = (None, None);
        for i in 0..3 {
            let (a, b) = (t.v[i], t.v[(i + 1) % 3]);
            let (da, db) = (d[i], d[(i + 1) % 3]);
            if da <= 0.0 {
                poly.push(a);
            }
            if (da <= 0.0 && db > 0.0) || (da > 0.0 && db <= 0.0) {
                let s = da / (da - db);
                let q = a.add(b.sub(a).scale(s));
                poly.push(q);
                if da <= 0.0 {
                    exit = Some(q);
                } else {
                    entry = Some(q);
                }
            }
        }
        if let (Some(a), Some(b)) = (entry, exit) {
            if a.sub(b).length() > 1e-12 {
                cut.push((a, b));
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            if let Some(mut nt) = mk([poly[0], poly[k], poly[k + 1]]) {
                nt.color_idx = t.color_idx;
                out.push(nt);
            }
        }
    }
    // Close the cut: chain its segments into loops and fill each loop in the wall's plane (the
    // cross-section of a cliff with an overhang is not convex, so a plain fan would fold over
    // itself). Each cap triangle runs the way its loop runs, so the winding matches the body.
    let up = Vec3::new(0.0, 1.0, 0.0);
    let along = wall.axis.cross(up);
    for lp in loops(&cut) {
        let flat: Vec<(f64, f64)> = lp.iter().map(|p| (p.dot(along), p.y)).collect();
        if crosses_itself(&flat) {
            // A body folded by simplifying cuts to an outline that crosses itself: a fan round
            // its middle, which still matches the body's winding edge for edge.
            let c = lp.iter().fold(Vec3::ZERO, |s, p| s.add(*p)).scale(1.0 / lp.len() as f64);
            for k in 0..lp.len() {
                if let Some(t) = mk([c, lp[k], lp[(k + 1) % lp.len()]]) {
                    out.push(t);
                }
            }
            continue;
        }
        let ccw = signed_area(&flat) > 0.0;
        for [a, b, c] in ear_clip(&flat) {
            let v = if ccw { [lp[a], lp[b], lp[c]] } else { [lp[a], lp[c], lp[b]] };
            if let Some(t) = mk(v) {
                out.push(t);
            }
        }
    }
    out
}

fn signed_area(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum()
}

/// True when two edges of the closed outline cross.
fn crosses_itself(pts: &[(f64, f64)]) -> bool {
    let n = pts.len();
    let cr = |o: (f64, f64), p: (f64, f64), q: (f64, f64)| (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0);
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (a, b, c, d) = (pts[i], pts[(i + 1) % n], pts[j], pts[(j + 1) % n]);
            if cr(a, b, c) * cr(a, b, d) < 0.0 && cr(c, d, a) * cr(c, d, b) < 0.0 {
                return true;
            }
        }
    }
    false
}

/// The cut's directed segments joined end to start into closed loops (open chains are dropped).
fn loops(cut: &[(Vec3, Vec3)]) -> Vec<Vec<Vec3>> {
    const TOL: f64 = 1e-7;
    let mut used = vec![false; cut.len()];
    let mut out = Vec::new();
    for start in 0..cut.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut lp = vec![cut[start].0, cut[start].1];
        loop {
            let end = *lp.last().unwrap();
            if lp.len() > 3 && end.sub(lp[0]).length() < TOL {
                lp.pop();
                break;
            }
            match (0..cut.len()).find(|&k| !used[k] && cut[k].0.sub(end).length() < TOL) {
                Some(k) => {
                    used[k] = true;
                    let p = cut[k].1;
                    // Back at a corner met before (not the start): the outline pinches there, so
                    // the part since then is a loop of its own.
                    if let Some(m) = (1..lp.len()).find(|&m| lp[m].sub(p).length() < TOL) {
                        let sub: Vec<Vec3> = lp.split_off(m);
                        if sub.len() >= 3 {
                            out.push(sub);
                        }
                    }
                    lp.push(p);
                }
                None => {
                    lp.clear();
                    break;
                }
            }
        }
        if lp.len() >= 3 {
            out.push(lp);
        }
    }
    out
}

/// Triangles (index triples) filling a simple polygon given in order (either way round).
fn ear_clip(pts: &[(f64, f64)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    let area: f64 = (0..n).map(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        a.0 * b.1 - b.0 * a.1
    }).sum();
    let ccw = area > 0.0;
    let mut idx: Vec<usize> = (0..n).collect();
    if !ccw {
        idx.reverse();
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut out = Vec::with_capacity(n.saturating_sub(2));
    let mut guard = 0;
    while idx.len() > 3 && guard < 4 * n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for k in 0..m {
            let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, c) <= 1e-14 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = pts[j];
                cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
            });
            if inside {
                continue;
            }
            out.push([ia, ib, ic]);
            idx.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            // Degenerate rest (collinear points): drop the flattest corner and go on.
            let m = idx.len();
            let k = (0..m)
                .min_by(|&x, &y| {
                    let f = |k: usize| cross(pts[idx[(k + m - 1) % m]], pts[idx[k]], pts[idx[(k + 1) % m]]).abs();
                    f(x).total_cmp(&f(y))
                })
                .unwrap_or(0);
            idx.remove(k);
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// Cut a closed body to the tile `[-half_w, half_w] × [-half_d, half_d]` and close each cut.
pub fn clip_to_tile(tris: Vec<Triangle>, half_w: f64, half_d: f64) -> Vec<Triangle> {
    let walls = [
        Wall { axis: Vec3::new(1.0, 0.0, 0.0), limit: half_w - CLIP_INSET_M },
        Wall { axis: Vec3::new(-1.0, 0.0, 0.0), limit: half_w - CLIP_INSET_M },
        Wall { axis: Vec3::new(0.0, 0.0, 1.0), limit: half_d - CLIP_INSET_M },
        Wall { axis: Vec3::new(0.0, 0.0, -1.0), limit: half_d - CLIP_INSET_M },
    ];
    drop_inside_out_pieces(walls.iter().fold(tris, |acc, w| clip_wall(acc, *w)))
}

/// A simplified body can hold small inside-out pockets; cut open by a wall and capped, one becomes
/// a piece of its own that faces inward. Such pieces are dropped when a larger piece faces out.
fn drop_inside_out_pieces(tris: Vec<Triangle>) -> Vec<Triangle> {
    use std::collections::HashMap;
    type Key = [i64; 3];
    let q = |v: Vec3| -> Key { [(v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64] };
    let edge = |t: &Triangle, e: usize| {
        let (a, b) = (q(t.v[e]), q(t.v[(e + 1) % 3]));
        if a < b { (a, b) } else { (b, a) }
    };
    let mut by_edge: HashMap<(Key, Key), Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for e in 0..3 {
            by_edge.entry(edge(t, e)).or_default().push(i);
        }
    }
    let mut piece = vec![usize::MAX; tris.len()];
    let mut vols: Vec<(usize, f64)> = Vec::new();
    for s in 0..tris.len() {
        if piece[s] != usize::MAX {
            continue;
        }
        let id = vols.len();
        piece[s] = id;
        let (mut stack, mut comp) = (vec![s], Vec::new());
        while let Some(u) = stack.pop() {
            comp.push(u);
            for e in 0..3 {
                for &v in &by_edge[&edge(&tris[u], e)] {
                    if piece[v] == usize::MAX {
                        piece[v] = id;
                        stack.push(v);
                    }
                }
            }
        }
        let c = comp.iter().fold(Vec3::ZERO, |a, &i| a.add(tris[i].v[0])).scale(1.0 / comp.len() as f64);
        let vol: f64 = comp
            .iter()
            .map(|&i| {
                let t = &tris[i];
                t.v[0].sub(c).dot(t.v[1].sub(c).cross(t.v[2].sub(c)))
            })
            .sum();
        vols.push((comp.len(), vol));
    }
    let biggest_out = vols.iter().filter(|v| v.1 > 0.0).map(|v| v.0).max().unwrap_or(0);
    let drop: Vec<bool> = vols.iter().map(|&(n, vol)| vol < 0.0 && n < biggest_out).collect();
    if !drop.iter().any(|&d| d) {
        return tris;
    }
    tris.into_iter().zip(piece).filter(|(_, p)| !drop[*p]).map(|(t, _)| t).collect()
}

/// True when any corner lies outside the tile.
pub fn outside_tile(tris: &[Triangle], half_w: f64, half_d: f64) -> bool {
    tris.iter().any(|t| t.v.iter().any(|p| p.x.abs() > half_w - CLIP_INSET_M || p.z.abs() > half_d - CLIP_INSET_M))
}
