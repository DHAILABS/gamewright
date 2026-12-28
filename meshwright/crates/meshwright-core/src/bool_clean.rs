//! Slice 29c: removing the slivers a boolean can leave (zero-length edges where two surfaces touch
//! or lie on each other, and flat triangles whose corner sits on the opposite edge).
//!
//! Short edges (under a millionth of the result's size) are collapsed when the collapse keeps the
//! surface 2-manifold (the link condition); a flat triangle with no short edge has its longest edge
//! flipped with the neighbour on the same input face. The result is checked afterwards; if the
//! clean-up could not keep it closed, the uncleaned result is kept.

use std::collections::{HashMap, HashSet};

use crate::boolean::{BoolResult, OutTri};
use crate::math::Vec3;

fn tri_area2(v: &[Vec3], t: [u32; 3]) -> f64 {
    let a = v[t[0] as usize];
    v[t[1] as usize].sub(a).cross(v[t[2] as usize].sub(a)).length()
}

pub fn clean(r: &mut BoolResult) {
    if r.tris.len() < 8 {
        return;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &r.verts {
        let a = p.to_array();
        for k in 0..3 {
            lo[k] = lo[k].min(a[k]);
            hi[k] = hi[k].max(a[k]);
        }
    }
    let diag = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt();
    let tol = diag * 1e-6;
    let backup_tris = r.tris.clone();
    let backup_verts = r.verts.clone();
    let backup_new = r.is_new.clone();
    let mut changed_total = weld_and_cancel(r, tol);
    let mut tris: Vec<Option<OutTri>> = r.tris.drain(..).map(Some).collect();
    // A fan of flat triangles (a strip as wide as a nudge, where two faces lay on one plane) is
    // absorbed one triangle per round, so allow many rounds; each round is linear.
    for _round in 0..64 {
        let mut changed = 0usize;
        // Vertex -> triangles.
        let mut vt: Vec<Vec<u32>> = vec![Vec::new(); r.verts.len()];
        for (i, t) in tris.iter().enumerate() {
            if let Some(t) = t {
                for &v in &t.v {
                    vt[v as usize].push(i as u32);
                }
            }
        }
        // Short edges, shortest first.
        let mut short: Vec<(f64, u32, u32)> = Vec::new();
        let mut seen: HashSet<(u32, u32)> = HashSet::new();
        for t in tris.iter().flatten() {
            for k in 0..3 {
                let (a, b) = (t.v[k], t.v[(k + 1) % 3]);
                let key = (a.min(b), a.max(b));
                let l = r.verts[a as usize].sub(r.verts[b as usize]).length();
                if l < tol && seen.insert(key) {
                    short.push((l, key.0, key.1));
                }
            }
        }
        short.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal).then((x.1, x.2).cmp(&(y.1, y.2))));
        let mut dead_v: HashSet<u32> = HashSet::new();
        for &(_, a, b) in &short {
            if dead_v.contains(&a) || dead_v.contains(&b) {
                continue;
            }
            let shared: Vec<u32> = vt[a as usize]
                .iter()
                .copied()
                .filter(|&ti| tris[ti as usize].as_ref().is_some_and(|t| t.v.contains(&b)))
                .collect();
            if shared.len() != 2 {
                continue;
            }
            let opp: HashSet<u32> = shared
                .iter()
                .filter_map(|&ti| tris[ti as usize].as_ref())
                .flat_map(|t| t.v.iter().copied().filter(|&x| x != a && x != b))
                .collect();
            let nb = |v: u32, vt: &Vec<Vec<u32>>| -> HashSet<u32> {
                vt[v as usize]
                    .iter()
                    .filter_map(|&ti| tris[ti as usize].as_ref())
                    .flat_map(|t| t.v.iter().copied())
                    .filter(|&x| x != v)
                    .collect()
            };
            let na = nb(a, &vt);
            let nbb = nb(b, &vt);
            let common: HashSet<u32> = na.intersection(&nbb).copied().filter(|&x| x != a && x != b).collect();
            if common != opp || opp.len() != 2 {
                continue;
            }
            // Keep an input vertex where there is one.
            let (keep, drop) = if r.is_new[a as usize] && !r.is_new[b as usize] { (b, a) } else { (a, b) };
            for &ti in &shared {
                tris[ti as usize] = None;
            }
            let moved: Vec<u32> = vt[drop as usize].clone();
            for ti in moved {
                if let Some(t) = tris[ti as usize].as_mut() {
                    for v in t.v.iter_mut() {
                        if *v == drop {
                            *v = keep;
                        }
                    }
                    vt[keep as usize].push(ti);
                }
            }
            vt[drop as usize].clear();
            dead_v.insert(drop);
            dead_v.insert(keep);
            changed += 1;
        }
        // Flat triangles with no short edge: flip the longest edge with the neighbour on the same
        // input face.
        let mut edge_tri: HashMap<(u32, u32), u32> = HashMap::new();
        for (i, t) in tris.iter().enumerate() {
            if let Some(t) = t {
                for k in 0..3 {
                    edge_tri.insert((t.v[k], t.v[(k + 1) % 3]), i as u32);
                }
            }
        }
        let mut touched: HashSet<u32> = HashSet::new();
        for i in 0..tris.len() {
            let Some(t) = tris[i].clone() else { continue };
            if touched.contains(&(i as u32)) {
                continue;
            }
            let mut longest = 0;
            let mut lmax = 0.0;
            for k in 0..3 {
                let l = r.verts[t.v[k] as usize].sub(r.verts[t.v[(k + 1) % 3] as usize]).length();
                if l > lmax {
                    lmax = l;
                    longest = k;
                }
            }
            if lmax <= 0.0 || tri_area2(&r.verts, t.v) / lmax >= tol {
                continue;
            }
            let (a, b, c) = (t.v[longest], t.v[(longest + 1) % 3], t.v[(longest + 2) % 3]);
            let Some(&j) = edge_tri.get(&(b, a)) else { continue };
            if touched.contains(&j) {
                continue;
            }
            let Some(u) = tris[j as usize].clone() else { continue };
            let d = *u.v.iter().find(|&&x| x != a && x != b).unwrap_or(&a);
            if d == a || d == c || edge_tri.contains_key(&(c, d)) || edge_tri.contains_key(&(d, c)) {
                continue;
            }
            // The flat triangle's corner c sits on the edge ab: split the neighbour (b, a, d) at
            // c, which absorbs the flat triangle. Both new triangles lie on the neighbour's face
            // and take its surface.
            let t1 = [a, d, c];
            let t2 = [d, b, c];
            // Only when both new triangles face the same way as the neighbour.
            let n_old = r.verts[a as usize].sub(r.verts[b as usize]).cross(r.verts[d as usize].sub(r.verts[b as usize]));
            let n1 = r.verts[d as usize].sub(r.verts[a as usize]).cross(r.verts[c as usize].sub(r.verts[a as usize]));
            let n2 = r.verts[b as usize].sub(r.verts[d as usize]).cross(r.verts[c as usize].sub(r.verts[d as usize]));
            if n1.dot(n_old) <= 0.0 || n2.dot(n_old) <= 0.0 {
                continue;
            }
            for k in 0..3 {
                edge_tri.remove(&(t.v[k], t.v[(k + 1) % 3]));
                edge_tri.remove(&(u.v[k], u.v[(k + 1) % 3]));
            }
            tris[i] = Some(OutTri { v: t1, ..u.clone() });
            tris[j as usize] = Some(OutTri { v: t2, ..u.clone() });
            for (ti, tv) in [(i as u32, t1), (j, t2)] {
                for k in 0..3 {
                    edge_tri.insert((tv[k], tv[(k + 1) % 3]), ti);
                }
            }
            touched.insert(i as u32);
            touched.insert(j);
            changed += 1;
        }
        changed_total += changed;
        if changed == 0 {
            break;
        }
    }
    // Compact.
    let kept: Vec<OutTri> = tris.into_iter().flatten().collect();
    let mut remap: Vec<u32> = vec![u32::MAX; r.verts.len()];
    let mut verts = Vec::new();
    let mut is_new = Vec::new();
    let mut out = Vec::with_capacity(kept.len());
    for mut t in kept {
        for v in t.v.iter_mut() {
            if remap[*v as usize] == u32::MAX {
                remap[*v as usize] = verts.len() as u32;
                verts.push(r.verts[*v as usize]);
                is_new.push(r.is_new[*v as usize]);
            }
            *v = remap[*v as usize];
        }
        out.push(t);
    }
    let plain: Vec<[u32; 3]> = out.iter().map(|t| t.v).collect();
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    let mut ok = true;
    for t in &plain {
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            ok = false;
        }
        for k in 0..3 {
            *directed.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
        }
    }
    for (&(a, b), &n) in &directed {
        if n != 1 || directed.get(&(b, a)).copied() != Some(1) {
            ok = false;
            break;
        }
    }
    if ok && !out.is_empty() {
        r.tris = out;
        r.verts = verts;
        r.is_new = is_new;
        r.collapsed = changed_total;
    } else {
        r.tris = backup_tris;
        r.verts = backup_verts;
        r.is_new = backup_new;
    }
}

/// Where two faces lay on one plane, the nudge leaves pairs of vertices a few grid units apart and
/// strips of triangles between them, often pinched so that no single edge can be collapsed. Merge
/// every cluster of vertices closer than `tol` (keeping an input vertex where there is one), drop
/// the triangles that fold to a line, and cancel pairs of the same triangle facing both ways.
/// Returns the number of vertices merged.
fn weld_and_cancel(r: &mut BoolResult, tol: f64) -> usize {
    let n = r.verts.len();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    fn find(p: &mut [u32], mut x: u32) -> u32 {
        while p[x as usize] != x {
            p[x as usize] = p[p[x as usize] as usize];
            x = p[x as usize];
        }
        x
    }
    // Only vertices on a short edge can be in a cluster, so look along edges.
    let mut merged = 0usize;
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for t in &r.tris {
        for k in 0..3 {
            let (a, b) = (t.v[k], t.v[(k + 1) % 3]);
            if a < b && r.verts[a as usize].sub(r.verts[b as usize]).length() < tol {
                pairs.push((a, b));
            }
        }
    }
    if pairs.is_empty() {
        return 0;
    }
    pairs.sort_unstable();
    pairs.dedup();
    for (a, b) in pairs {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra == rb {
            continue;
        }
        // The root is an input vertex where there is one, else the lower index.
        let a_first = match (r.is_new[ra as usize], r.is_new[rb as usize]) {
            (false, true) => true,
            (true, false) => false,
            _ => ra < rb,
        };
        let (keep, drop) = if a_first { (ra, rb) } else { (rb, ra) };
        parent[drop as usize] = keep;
        merged += 1;
    }
    let mut out: Vec<OutTri> = Vec::with_capacity(r.tris.len());
    for t in r.tris.drain(..) {
        let v = [find(&mut parent, t.v[0]), find(&mut parent, t.v[1]), find(&mut parent, t.v[2])];
        if v[0] == v[1] || v[1] == v[2] || v[0] == v[2] {
            continue;
        }
        out.push(OutTri { v, ..t });
    }
    // Cancel opposite pairs: the same three vertices in reverse order.
    let canon = |v: [u32; 3]| -> ([u32; 3], bool) {
        let m = (0..3).min_by_key(|&k| v[k]).unwrap_or(0);
        let rot = [v[m], v[(m + 1) % 3], v[(m + 2) % 3]];
        if rot[1] < rot[2] {
            (rot, true)
        } else {
            ([rot[0], rot[2], rot[1]], false)
        }
    };
    let mut groups: HashMap<[u32; 3], (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (i, t) in out.iter().enumerate() {
        let (key, fwd) = canon(t.v);
        let g = groups.entry(key).or_default();
        if fwd {
            g.0.push(i);
        } else {
            g.1.push(i);
        }
    }
    let mut dead = vec![false; out.len()];
    for (f, b) in groups.values() {
        for (&i, &j) in f.iter().zip(b.iter()) {
            dead[i] = true;
            dead[j] = true;
        }
    }
    r.tris = out.into_iter().zip(dead).filter(|(_, d)| !d).map(|(t, _)| t).collect();
    merged
}

/// Smallest altitude of any triangle relative to the mesh's size, for tests and reports.
pub fn worst_sliver(verts: &[Vec3], tris: &[[u32; 3]]) -> f64 {
    let mut worst = f64::INFINITY;
    for t in tris {
        let mut lmax: f64 = 0.0;
        for k in 0..3 {
            lmax = lmax.max(verts[t[k] as usize].sub(verts[t[(k + 1) % 3] as usize]).length());
        }
        if lmax > 0.0 {
            worst = worst.min(tri_area2(verts, *t) / lmax);
        } else {
            worst = 0.0;
        }
    }
    worst
}
