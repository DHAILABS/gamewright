//! Slice 29d: the true thinnest reading of a printed solid.
//!
//! `thinnest_mm` (slice 29) is the thickness under which the thinnest 2% of a part's area lies.
//! That shrugs off single bad rays but is not a minimum, and on a large part it can read well above
//! a thin patch that the `below_…` areas count. Here every triangle gets the thickness of its
//! *patch*: the triangles of the same part whose centres lie within `r` of its own, sorted by
//! thickness, read where their area reaches `floor` (the minimum detail squared). One stray ray
//! on a small triangle cannot reach that area alone; a real thin patch can. The smallest patch
//! reading of a part is its `min_mm`, at that triangle's centre.

use std::collections::HashMap;

/// One triangle's thickness reading.
#[derive(Clone, Copy)]
pub struct Reading {
    pub centre: [f64; 3],
    pub thick: f64,
    pub area: f64,
    /// Part index (`u32::MAX` for surfaces no part made: hollows, drain holes).
    pub group: u32,
}

/// The patch reading of every triangle (`f64::INFINITY` where its patch has too little area or no
/// finite reading). A group whose patches all fall short (its thin area is scattered, or the group
/// is smaller than `floor`) reads over the whole group instead, given to its thinnest triangle.
pub fn patch_minima(rs: &[Reading], r: f64, floor: f64) -> Vec<f64> {
    let n = rs.len();
    if n == 0 {
        return Vec::new();
    }
    let r = r.max(1e-12);
    let key = |g: u32, p: [f64; 3]| -> (u32, i64, i64, i64) { (g, (p[0] / r).floor() as i64, (p[1] / r).floor() as i64, (p[2] / r).floor() as i64) };
    let mut cells: HashMap<(u32, i64, i64, i64), Vec<u32>> = HashMap::new();
    let mut group_area: HashMap<u32, f64> = HashMap::new();
    for (i, x) in rs.iter().enumerate() {
        if x.area <= 0.0 {
            continue;
        }
        cells.entry(key(x.group, x.centre)).or_default().push(i as u32);
        *group_area.entry(x.group).or_insert(0.0) += x.area;
    }
    let r2 = r * r;
    let out: Vec<f64> = crate::print_threads::par_map(n, |i| {
        let x = &rs[i];
        if x.area <= 0.0 {
            return f64::INFINITY;
        }
        let fl = floor.min(group_area.get(&x.group).copied().unwrap_or(0.0));
        let (g, kx, ky, kz) = key(x.group, x.centre);
        let mut near: Vec<(f64, f64)> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(v) = cells.get(&(g, kx + dx, ky + dy, kz + dz)) {
                        for &j in v {
                            let y = &rs[j as usize];
                            let d = [y.centre[0] - x.centre[0], y.centre[1] - x.centre[1], y.centre[2] - x.centre[2]];
                            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= r2 {
                                near.push((y.thick, y.area));
                            }
                        }
                    }
                }
            }
        }
        quantile_at(&mut near, fl)
    });
    let mut out = out;
    // Groups with no patch reading: read the whole group.
    let mut groups: Vec<u32> = group_area.keys().copied().collect();
    groups.sort_unstable();
    for g in groups {
        let idx: Vec<usize> = (0..n).filter(|&i| rs[i].group == g && rs[i].area > 0.0).collect();
        if idx.iter().any(|&i| out[i].is_finite()) {
            continue;
        }
        let mut all: Vec<(f64, f64)> = idx.iter().map(|&i| (rs[i].thick, rs[i].area)).collect();
        let fl = floor.min(group_area[&g]);
        let v = quantile_at(&mut all, fl);
        if !v.is_finite() {
            continue;
        }
        let thinnest = idx.iter().copied().min_by(|&a, &b| rs[a].thick.partial_cmp(&rs[b].thick).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
        if let Some(i) = thinnest {
            out[i] = v;
        }
    }
    out
}

/// The centres of the `k × k` sub-triangles of `t` (each a `1 / k²` share of its area).
pub fn sub_centres(t: &[[f64; 3]; 3], k: usize) -> Vec<[f64; 3]> {
    let at = |u: f64, v: f64| -> [f64; 3] {
        let w = 1.0 - u - v;
        [t[0][0] * w + t[1][0] * u + t[2][0] * v, t[0][1] * w + t[1][1] * u + t[2][1] * v, t[0][2] * w + t[1][2] * u + t[2][2] * v]
    };
    let kf = k as f64;
    let mut out = Vec::with_capacity(k * k);
    for i in 0..k {
        for j in 0..(k - i) {
            let (u, v) = (i as f64, j as f64);
            // Upward sub-triangle (u, v), (u + 1, v), (u, v + 1).
            out.push(at((u + 1.0 / 3.0) / kf, (v + 1.0 / 3.0) / kf));
            // Downward one (u + 1, v), (u + 1, v + 1), (u, v + 1), where it exists.
            if i + j + 1 < k {
                out.push(at((u + 2.0 / 3.0) / kf, (v + 2.0 / 3.0) / kf));
            }
        }
    }
    out
}

/// The reading where the area of `v` (sorted by thickness) first reaches `floor`.
fn quantile_at(v: &mut [(f64, f64)], floor: f64) -> f64 {
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut acc = 0.0;
    for (t, a) in v.iter() {
        acc += a;
        if acc >= floor * (1.0 - 1e-9) {
            return *t;
        }
    }
    f64::INFINITY
}

/// The smallest reading and where it is: `(mm, group, centre)`, ties to the lowest index.
pub fn smallest(rs: &[Reading], patch: &[f64]) -> Option<(f64, u32, [f64; 3])> {
    let mut best: Option<(f64, u32, [f64; 3])> = None;
    for (i, &p) in patch.iter().enumerate() {
        if p.is_finite() && best.map(|b| p < b.0).unwrap_or(true) {
            best = Some((p, rs[i].group, rs[i].centre));
        }
    }
    best
}
